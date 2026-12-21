# 步骤 01：shared 层——信号事件常量与 JobKind::Seal

> 文件：`src/shared/events.rs`、`src/shared/models/agent_run_job.rs`
> 依赖：无（本计划地基）

---

## 目标

新增 web seal 结果事件常量；题卡事件由"数据事件（整卡 DTO）"改为"信号事件（无 payload）"；队列新增 Seal job 类型。

---

## 模块结构

```
src/shared/
├── events.rs              [改]
└── models/agent_run_job.rs [改]
```

---

## 核心定义

```rust
// events.rs 改动
/// 题卡变化信号（ADR-018 决策 5 单通道修订）：无 payload，客户端收到后重拉
/// GET /interview/questions。出卡/闭合/回填共用；数据一律 GET 单真源
pub const EV_QUESTION_CARDS_CHANGED: &str = "question_cards_changed";
// 删除 EV_QUESTION_CARD（"question_card_updated"）——数据事件语义废弃，
// 调用点在步骤 02 一并切换，本步骤先加新常量保编译

/// web seal 直触发拒绝（ADR-019）：OpenGaps 缺口清单 / MissingArtifacts 等守卫
/// 拒绝时由 Seal job NOTIFY，payload { reason: String }；UnconfirmedItems 仍走
/// EV_SEAL_BLOCKED（紫卡语义不变），成功走既有 EV_BASELINE_SEALED
pub const EV_SEAL_REJECTED: &str = "seal_rejected";

// agent_run_job.rs 改动
pub enum JobKind {
    Start,
    Resume,
    Summarize,
    /// 基线定稿 web 直触发（ADR-019）：payload {}（无参数，执行体自查 open 基线）
    #[sea_orm(string_value = "seal")]
    Seal,
}
// as_str() 补 "seal" 分支
```

---

## 调用关系

```
步骤 02（agent 三处 NOTIFY 点）──用 EV_QUESTION_CARDS_CHANGED
步骤 04（worker Seal 分支）──用 JobKind::Seal + EV_SEAL_REJECTED
步骤 05（gateway 端点）──用 JobKind::Seal 入队
步骤 03（gateway SSE）──用 EV_QUESTION_CARDS_CHANGED
步骤 06/07（前端）──用 "question_cards_changed" / "seal_rejected" 事件名
```

---

## 设计要点

1. **事件名不换通道**：仍走 PG NOTIFY fde_events 信封（ADR-007），只改 kind 与 payload 语义，SSE 骨架零改动。
2. **Seal payload 为空**：执行体自查 open 基线，避免 gateway 与执行体对"哪个基线"产生两份判定。
3. **保留 EV_SEAL_BLOCKED / EV_BASELINE_SEALED 既有语义**：紫卡只绑 UnconfirmedItems（ADR-015 修订不变）；成功事件 baseline_domain::seal_baseline 内已 NOTIFY，Seal job 不重复发。
4. JobKind 是 serde snake_case 序列化（`#[sea_orm(string_value)]`），新值无需迁移（VARCHAR 列）。
