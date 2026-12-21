# 步骤 02：状态机合法流转表三态化

> 文件：`src/shared/state.rs`
> 依赖：[01](./01-migration-entities.md)（枚举变体已收缩）

---

## 目标

`state::transition` 合法流转表收敛为三态四条边，baselined 成为无出边终态；版本递增规则同步更新。

---

## 模块结构

```
src/shared/
└── state.rs            ← 唯一改动点（合法流转表 + 文档注释 + version 规则）
```

---

## 核心定义

```rust
/// 合法流转（ADR-004 修订）：
/// - drafted → confirmed          （用户确认；不动版本）
/// - confirmed → drafted          （用户回退 / Agent 修改重开；version + 1）
/// - confirmed → baselined        （seal 批量流转；不动版本——版本语义只随内容变更递增）
/// baselined 无出边：终态禁写（domain-extra-rule §5），变更由 ADR-011 周期物化副本承载。
pub fn transition(
    req: &RequirementModel,
    to: RequirementStatus,
) -> Result<RequirementModel, StateError> {
    // 校验：matches!((&req.status, &to), (Drafted, Confirmed) | (Confirmed, Drafted) | (Confirmed, Baselined))
    // 版本：Confirmed → Drafted 时 version + 1，其余流转 version 不变
    // 同状态重复流转幂等放行（现有语义保留）
}
```

---

## 调用关系

```
requirement_domain::write_requirement(Add/Modify)  ──► state::transition
requirement_domain::user_confirm / user_rollback   ──► state::transition（步骤 04）
baseline_domain::seal_baseline                     ──► state::transition（confirmed→baselined，步骤 03）
```

---

## 设计要点

1. **version 递增收敛到一条边**：原 `baselined→drafted` 出边删除后，只有 `confirmed→drafted` 跳版本；`drafted→confirmed` 与 `confirmed→baselined` 均不动版本——版本号语义 = "内容变更次数 + 1"，与 baseline_items.before_version 对账口径一致。
2. **幂等放行语义保留**：transition 对同状态流转放行（返回原条目），使 confirm 接口对已确认条目天然幂等（步骤 06 直接复用）。
3. **文档注释即契约**：state.rs 头部注释是状态机的唯一权威描述，随本步骤重写（database-contract 引用该口径）。
4. 静态检测无需新增：删除的枚举变体 `Raw/Clarifying` 在编译期即消灭一切旧流转路径，domain_checks 现有字面量旁路检测继续有效。
