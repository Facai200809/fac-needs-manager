# 步骤 04：需求领域服务——Add 挂基线与用户操作入口

> 文件：`src/shared/requirement_domain.rs`
> 依赖：[03](./03-baseline-materialization.md)（active 基线口径、物化后的条目归属）

---

## 目标

write_requirement 对齐物化模型（Add 挂 active 基线 + origin_id；Modify/Retire 目标收窄到 active 基线）；新增用户侧确认/回退/废弃入口（豁免 sources、复用守卫链）；列表 scope 收窄。

---

## 模块结构

```
src/shared/
└── requirement_domain.rs   ← write_requirement 扩展 + user_confirm/user_rollback/user_retire + list_requirements scope
```

---

## 核心定义

```rust
// ── write_requirement 扩展（守卫链不变：NoOpenBaseline → MissingSource → NotFound）──
// WriteOp::Add：
//   status = drafted；baseline_id = active.id；origin_id = 自身 id（新链首）
//   其余守卫不变（sources/rationale 强制——Agent 通道）
// WriteOp::Modify { requirement_id }：
//   目标守卫升级：条目存在未删 且 requirement.baseline_id == active.id
//     （baselined 行不属于 open 基线 → NotFound 挡下，终态禁写由 scope 保证而非单靠 transition）
//   transition → Drafted（confirmed 重开跳版本 / drafted 原态），重写内容
// WriteOp::Retire { requirement_id }：目标 scope 同 Modify；其余不变（软删 + 登记）

// ── 用户操作入口（豁免 sources 的唯一通道；ADR-004 修订）──
pub async fn user_confirm(
    db: &DatabaseConnection, project_id: i64, requirement_id: i64,
) -> Result<RequirementModel, UserOpError> {
    // 守卫：active 基线存在（NoOpenBaseline）；条目存在未删且属 active 基线（NotFound）
    // transition → Confirmed（幂等：已 confirmed 原样返回）
    // 不落 baseline_items：确认是状态拍板不是内容变更，登记口径只挂 add/modify/retire
}

pub async fn user_rollback(
    db: &DatabaseConnection, project_id: i64, requirement_id: i64,
) -> Result<RequirementModel, UserOpError> {
    // 守卫同上；transition → Drafted（version + 1）
    // 不落 baseline_items：内容未变，登记留给后续 Agent Modify（避免双登记）
    // drafted → 409 语义（UserOpError::NotConfirmed）
}

pub async fn user_retire(
    db: &DatabaseConnection, project_id: i64, requirement_id: i64, rationale: String,
) -> Result<WriteOutcome, UserOpError> {
    // rationale 必填（空 → UserOpError::RationaleRequired）
    // 内部走 write_requirement 的 Retire 分支共享事务与登记逻辑，但豁免 sources 校验
    // （实现：将守卫 2 抽为按通道参数化，Agent 通道保持强制；用户通道 rationale 落 baseline_items）
}

// ── 列表 scope ──
pub enum RequirementView {
    /// 看板三列：active（或最新）基线内未删条目
    Active,
    /// 已废弃筛选：全项目未删视图下的 retired 行（deleted_at 非空，按 updated_at 降序）
    Retired,
}
pub async fn list_requirements(
    db: &DatabaseConnection, project_id: i64, view: RequirementView,
) -> Result<Vec<RequirementOut>> { /* ... */ }
// get_requirement 签名不变（详情含 sources/clarifications）
```

---

## 调用关系

```
gateway::api::requirements ──► user_confirm / user_rollback / user_retire / list_requirements   （步骤 06）
agent tools::requirement_write ──► write_requirement（Agent 通道，sources 强制）                  （步骤 05）
所有写路径 ──► state::transition（唯一入口）+ baseline_domain::insert_item（自动登记）
```

---

## 设计要点

1. **豁免口子只给用户通道**：不通过给 write_requirement 加"可选 sources"参数实现豁免——那会 weaken Agent 通道的溯源强制。独立 user_* 入口 + 共享内部事务逻辑，豁免面最小且静态可见。
2. **确认/回退不落变更登记**：baseline_items 语义 = 内容与集合变更（add/modify/retire）；状态拍板不动内容，登记会产生"无内容差异的 modify 行"，污染 diff 与变更缘由。
3. **目标 scope 校验即终态禁写的第一道防线**：baselined 行物理上属于 sealed 基线，`baseline_id == active.id` 的守卫让它连 NotFound 之外的操作面都没有；transition 的终态校验（步骤 02）是第二道。
4. **user_retire 的 rationale 直接复用 baseline_items.rationale 列**：人话理由即变更缘由，契约不新增字段。
5. **Retired 视图不做基线过滤**：废弃行留在原基线，跨周期对账"这条为什么没了"需要全量视野（讨论稿 D9）。
