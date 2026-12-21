# 步骤 3：需求条目写服务（守卫 + 自动登记 + 溯源）

> 文件：`src/shared/requirement_domain.rs`、`src/shared/state.rs`
> 依赖：[步骤 1](./01-migration-entities.md)、[步骤 2](./02-baseline-domain.md)

---

## 目标

条目写唯一入口（ADR-013 requirement_write 的领域内核）：Add/Modify/Retire 三操作，守卫链 = 单一活跃基线 → 条目只读 → 状态机合法流转，写入自动落变更登记。

---

## 模块结构

```
src/shared/requirement_domain.rs     [新]
src/shared/state.rs                  [改] 合法流转表 + baselined→drafted
src/shared/mod.rs                    [改] pub mod requirement_domain;
```

---

## 核心定义

```rust
//! 需求条目写唯一入口（ADR-011 条目只读守卫 / ADR-013 写入自动登记）。

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("当前无进行中的基线（open），需求条目只读；请先开新变更周期")]
    NoOpenBaseline,
    #[error("条目 {0} 不存在或已停用")]
    NotFound(i64),
    #[error(transparent)]
    Baseline(#[from] crate::shared::baseline_domain::BaselineError),
    #[error(transparent)]
    State(#[from] crate::shared::state::StateError),
    #[error("溯源缺失：变更缘由必须携带客户原话来源")]
    MissingSource,
    #[error(transparent)]
    Db(#[from] sea_orm::DbErr),
}

/// 溯源引用（客户原话 / 附件 / 解析产物）
pub struct SourceRef { pub kind: SourceKind, pub ref_id: i64, pub quote: Option<String> }

/// 条目内容载荷（Add/Modify 必填，Retire 忽略）
pub struct RequirementPayload {
    pub title: String,
    pub story: String,                       // 作为/想要/以便
    pub acceptance_criteria: Value,          // Gherkin 数组
    pub rationale: String,                   // 变更缘由（写入 baseline_items.rationale）
    pub sources: Vec<SourceRef>,             // 强制非空（MissingSource）
}

pub enum WriteOp {
    Add,
    Modify { requirement_id: i64 },
    Retire { requirement_id: i64 },
}

pub struct WriteOutcome { pub requirement: requirement::Model, pub item: baseline_item::Model }

/// 唯一写入口（Add/Modify/Retire 同事务）：
///   守卫链：
///     1. baseline_domain::active_baseline → None 则 NoOpenBaseline（条目只读守卫）
///     2. sources 非空（MissingSource），rationale 非空
///     3. 条目级守卫：Modify/Retire 目标必须存在且未删
///   操作语义：
///     Add      → 插入 requirements(status=drafted, version=1) + 写 sources
///     Modify   → 经 state::transition 置 drafted（confirmed/baselined→drafted：version+1，
///                变更重开）后重写内容；drafted/clarifying 条目原态更新不跳版本
///     Retire   → deleted_at = now（软删）
///   自动登记：baseline_domain::insert_item(baseline.id, requirement.id, op 对应 ChangeOp,
///             rationale, modify/retire 记 before_version)
pub async fn write_requirement(db: &DatabaseConnection, project_id: i64,
    op: WriteOp, payload: RequirementPayload) -> Result<WriteOutcome, WriteError>;

/// 只读查询（requirement_query 工具内核）：列表（过滤已删，可按状态过滤）/ 单条详情含 sources
pub async fn list_requirements(db: &DatabaseConnection, project_id: i64,
    status: Option<RequirementStatus>) -> Result<Vec<requirement::Model>, WriteError>;
pub async fn get_requirement(db: &DatabaseConnection, project_id: i64, requirement_id: i64)
    -> Result<(requirement::Model, Vec<requirement_source::Model>), WriteError>;
```

`state.rs` 合法流转表追加一行：

```rust
| (RequirementStatus::Baselined, RequirementStatus::Drafted)
// 注释：变更重开（ADR-011）：新 open 周期修改已定稿条目；version + 1 与 confirmed→drafted 同规则
```

---

## 调用关系

```
agent/tools/requirement_write ─► write_requirement
                                   │ 守卫: baseline_domain::active_baseline
                                   │ 登记: baseline_domain::insert_item
                                   │ 流转: state::transition（唯一入口，红线 §4）
                                   └ 溯源: requirement_sources 直写（本模块是唯一写点）
agent/tools/requirement_query ─► list_requirements / get_requirement
gateway/api/requirements（看板）─► list_requirements（复用过滤已删口径）
```

---

## 设计要点

1. **守卫顺序先基线后条目**："无 open 基线 → 全部只读"是最外层守卫，先挡面后挡点，错误信息直接指导模型下一步（先 baseline_create）
2. **baselined→drafted 只经由本服务**：transition() 虽放开该边，但无 open 基线时 write_requirement 已在第一道守卫拒绝——"开新基线才能改旧条目"的语义由两层共同保证
3. **Add 初始态定为 drafted**：requirement_write 的载荷已是结构化产出（story + Gherkin），raw 留给"尚未结构化的原始素材"，与状态机语义对齐
4. **溯源强制在服务层校验**：MissingSource 让模型拿到明确错误（带怎么补救的提示），而不是落库后追溯链残缺
5. **自动登记消灭独立登记工具**：ADR-013 已决策；本服务是登记的唯一触发点，"写入与登记不一致"在结构上不可能
