# 步骤 2：基线生命周期领域服务

> 文件：`src/shared/baseline_domain.rs`、`src/shared/mod.rs`
> 依赖：[步骤 1](./01-migration-entities.md)

---

## 目标

基线生命周期唯一入口（ADR-011）：create / active / seal / list，全部体系红线（单一活跃、sealed 不可变、seal 驱动条目流转）编译进此模块语义。

---

## 模块结构

```
src/shared/baseline_domain.rs        [新]（仿 state.rs：领域错误 + 入口函数）
src/shared/mod.rs                    [改] pub mod baseline_domain;
```

---

## 核心定义

```rust
//! 基线生命周期唯一入口（ADR-011）。所有基线写操作必须经此模块。

#[derive(Debug, thiserror::Error)]
pub enum BaselineError {
    #[error("已有进行中的基线（open），定稿后才能开新周期")]
    OpenExists,
    #[error("基线不存在")]
    NotFound,
    #[error("基线已定稿，不可再变更")]
    AlreadySealed,
    #[error("存在 {0} 个未确认条目，全部 confirmed 后才能定稿")]
    UnconfirmedItems(i64),
    #[error(transparent)]
    Db(#[from] sea_orm::DbErr),
    #[error(transparent)]
    State(#[from] crate::shared::state::StateError),
}

/// 项目创建时挂接基线 #1（幂等：已有任何基线则直接返回既有首条）
pub async fn ensure_initial_baseline(db: &DatabaseConnection, project_id: i64)
    -> Result<baseline::Model, BaselineError>;

/// 新开变更周期（守卫：无 open 基线才可创建；version_no = max + 1）
pub async fn create_baseline(db: &DatabaseConnection, project_id: i64, reason: &str)
    -> Result<baseline::Model, BaselineError>;

/// 查询活跃基线（open）；无则 None
pub async fn active_baseline(db: &DatabaseConnection, project_id: i64)
    -> Result<Option<baseline::Model>, BaselineError>;

/// 定稿（唯一 seal 入口；同事务完成三件事）：
///   1. 校验：baseline 必须 open；本基线涉及条目全部 confirmed（否则 UnconfirmedItems）
///   2. 条目流转：涉及条目逐个经 state::transition(confirmed → baselined) 更新
///   3. 快照冻结：全量未删条目序列化 JSON → snapshot；与上一版 sealed 快照 diff → diff_from
///      status 置 sealed
pub async fn seal_baseline(db: &DatabaseConnection, project_id: i64, baseline_id: i64)
    -> Result<baseline::Model, BaselineError>;

/// 列表（version_no 降序）+ 每条带 items 与 pendingCount（未 confirmed 计数，现算）
pub async fn list_with_progress(db: &DatabaseConnection, project_id: i64)
    -> Result<Vec<BaselineOut>, BaselineError>;

/// 变更登记写入口（供 requirement_domain 调用；不对外暴露给 agent/gateway）
pub(crate) async fn insert_item(db: &DatabaseConnection, project_id: i64, baseline_id: i64,
    requirement_id: i64, op: ChangeOp, rationale: &str, before_version: Option<i32>) -> anyhow::Result<()>;
```

---

## 调用关系

```
gateway/projects(create)  ──► ensure_initial_baseline
agent/tools/baseline_create ─► create_baseline（OpenExists → 错误结果回模型）
agent/tools/baseline_query ──► active_baseline / list_with_progress
gateway/questionnaire(submit, purpose=baseline_seal) ──► seal_baseline
                                 seal_baseline ──► state::transition（条目流转，红线 §4）
                                 seal_baseline ──► events::notify_event(EV_BASELINE_SEALED)
requirement_domain ────────────► insert_item（变更登记）
```

---

## 设计要点

1. **seal 是三件事同事务**：条目流转、快照冻结、状态翻转必须原子——半途崩溃会出现"条目已 baselined 但快照未冻"的裂缝，违背 checkpoint 同事务同级的领域约束（domain-extra-rule §3 精神）
2. **快照取"全量未删条目"而非"仅本基线涉及条目"**：基线的语义是"全部需求的划线时刻"，增量差异由 baseline_items 承载
3. **seal 前置校验未 confirmed 条目**：问卷确认是人的动作，模型可能提前发起确认卷；fail-fast 把"变更没做完"挡在 seal 门外（G6 风格）
4. **seal 成功发 `EV_BASELINE_SEALED`**：前端需要即时感知"周期已定格"（后续 005 计划的产物冻结提示也依赖此事件），事件常量在 `shared/events.rs` 新增
5. **insert_item 收拢为 pub(crate)**：变更登记只允许经 requirement_domain（写入自动登记），工具与 gateway 无独立登记通道，杜绝漏登
