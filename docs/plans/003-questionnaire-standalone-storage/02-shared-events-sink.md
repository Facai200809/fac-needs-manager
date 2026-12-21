# 步骤 02：事件信封与 notify_event 下沉 shared

> 文件：`src/shared/events.rs`（新增）、`src/worker/runner.rs`（修改）、`src/gateway/sse.rs`（修改）
> 依赖：无

---

## 目标

把 `RunEvent`、`notify_event`（pg_notify 封装）与全部事件名常量从 `worker::runner` 下沉到 `shared::events`，gateway / worker 共用，同时消除现有 `gateway::sse → worker::runner` 的常量 import 依赖偏差。

---

## 模块结构

```
src/shared/
├── events.rs    [新增]
└── mod.rs / lib.rs [修改] 登记
src/worker/runner.rs  [修改] 删本地定义，改 use crate::shared::events
src/gateway/sse.rs    [修改] 事件常量改 use crate::shared::events（原 use crate::worker::runner）
```

---

## 核心定义

```rust
// src/shared/events.rs
//! SSE 事件通道统一出口：worker（run 生命周期 + 问卷）与 gateway（问卷提交）共用。
//! 通道语义见 ADR-007（PG LISTEN/NOTIFY fde_events）。

pub const EV_RUN_STARTED: &str = "run_started";
pub const EV_AGENT_DELTA: &str = "agent_delta";
pub const EV_AGENT_SUSPENDED: &str = "agent_suspended";
pub const EV_RUN_FINISHED: &str = "run_finished";
pub const EV_RUN_FAILED: &str = "run_failed";
/// 问卷变更（出卷/提交/取代/作废），ADR-009
pub const EV_QUESTIONNAIRE_UPDATED: &str = "questionnaire_updated";

/// NOTIFY 事件信封（<8000B）
pub struct RunEvent {
    pub project_id: i64,
    pub kind: String,
    pub payload: serde_json::Value, // serde(rename_all = "camelCase")
}

/// pg_notify('fde_events', 信封)——从 worker::runner 原样搬移，签名不变
pub fn notify_event(db: &DatabaseConnection, ev: &RunEvent) -> anyhow::Result<()>
```

---

## 调用关系

```
worker/runner.rs        ──use──▶ shared::events::{RunEvent, notify_event, EV_*}
worker/questionnaire.rs ──use──▶（步骤 04 新增消费方）
gateway/api/questionnaire.rs ──use──▶（步骤 06 新增消费方）
gateway/sse.rs          ──use──▶ shared::events::{EV_*}（替换原 worker::runner 来源）
```

---

## 设计要点

1. **复用决策记录（用户已确认）**：gateway submit 也需要 NOTIFY，而 notify_event 在 worker 内、gateway 引用违反依赖红线 → 用户选择**下沉 shared**（方案 A），不复制第二份 pg_notify 实现。
2. **顺带修复既有偏差**：`gateway/sse.rs` 目前 `use crate::worker::runner::{EV_*}`，属 gateway→worker 红线偏差；下沉后统一改为 `crate::shared::events`。
3. **纯搬移不改行为**：notify_event 的 8000B 超限告警、tokio spawn 异步执行等语义原样保留；runner.rs 删除后不留注释尸体（coding-rule §7）。
4. **EV_QUESTIONNAIRE_UPDATED 在此定义**：白名单（sse.rs）与生产方（worker/gateway）共用同一常量，避免字符串字面量漂移。
