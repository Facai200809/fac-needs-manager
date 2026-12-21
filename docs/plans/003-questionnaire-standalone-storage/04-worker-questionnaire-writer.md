# 步骤 04：worker 出卷写入（幂等 / 取代 / 作废）+ NOTIFY

> 文件：`src/worker/questionnaire.rs`（新增）、`src/worker/runner.rs`（修改）
> 依赖：[步骤 01](./01-shared-models-migration.md)、[步骤 02](./02-shared-events-sink.md)

---

## 目标

worker 在 run 挂起时将 `suspendedCalls` 展开出卷落库（幂等），同 run 旧 collecting 轮置 superseded，run 收口时未提交轮次置 invalidated；每次变更 NOTIFY `questionnaire_updated`。

---

## 模块结构

```
src/worker/
├── questionnaire.rs   [新增] 问卷写侧领域逻辑（worker 唯一问卷写入口）
└── runner.rs          [修改] 挂起/收口分支接入
```

---

## 核心定义

```rust
// src/worker/questionnaire.rs
//! 出卷真源：run.state.suspendedCalls 仍保留（checkpoint 契约不动），
//! 问卷表是其"面向人"的展开副本 + 溯源真源。

/// 出卷入参快照（自 SuspendedCall 解析，避免 questionnaire.rs 依赖 agent 模块细节）
pub struct SuspendSnapshot {
    pub tool_use_id: String,
    pub questions: Vec<QuestionDraft>,
}
pub struct QuestionDraft {
    pub key: String,          // question_id 缺省回退下标字符串
    pub text: String,
    pub options: Option<Vec<String>>,
    pub multi_select: bool,
}

/// 挂起出卷（幂等）：
/// 1) 按 run_id 查既有轮次；存在 tool_use_ids 集合相同的 collecting 轮 → 直接返回（重试/重放不重复出卷）
/// 2) 同 run 存在其他 collecting 轮 → 置 superseded（逐轮 NOTIFY）
/// 3) 新建 round(collecting) + items(unanswered)，NOTIFY（progress 0/N）
pub async fn ensure_rounds_on_suspend(
    db: &DatabaseConnection,
    project_id: i64,
    run_id: i64,
    batch: i32,
    turn: Option<i32>,
    summary: Option<&str>,
    snapshots: &[SuspendSnapshot],
) -> anyhow::Result<()>

/// run 收口（completed/failed/budget_exhausted）：该 run 仍 collecting 的轮次 → invalidated，逐轮 NOTIFY
pub async fn invalidate_rounds_on_finish(
    db: &DatabaseConnection,
    project_id: i64,
    run_id: i64,
) -> anyhow::Result<()>

/// 统一事件出口：kind = EV_QUESTIONNAIRE_UPDATED
/// payload = { roundId, status, progress: { answered, total } }
fn notify_round(db: &DatabaseConnection, project_id: i64, round_id: i64, status: &str, answered: i64, total: i64) -> anyhow::Result<()>
```

runner.rs 接入点（**时序红线：先出卷、后 complete**）：

```rust
// Suspended 分支（LoopOutcome::Suspended）：
// ① 先出卷（幂等）——必须发生在 queue.complete 之前：
//    崩溃若落在 complete 前，job 未完成会被重试，幂等 ensure 自愈；
//    若先 complete 再出卷，则"job 已完成但问卷未落库"的窗口不可恢复
//    （run 永久 waiting 且无问卷轮次，用户无法作答）。
let snapshots: Vec<SuspendSnapshot> = suspended_calls.iter().map(snapshot_from_call).collect();
questionnaire::ensure_rounds_on_suspend(
    &deps.db, project_id, /* run_id 见下 */, batch, turn,
    /* summary */ outcome_text.as_deref(), &snapshots,
).await?;
// ② 再 complete + NOTIFY agent_suspended
deps.queue.complete(job.id).await?;
notify_event(..., EV_AGENT_SUSPENDED, ...)?;

// run_id / batch / turn 取值：Suspended 分支作用域内 store 已被 move 进 LoopEngine、
// Start 分支无 run 变量——实现时在 Start/Resume 分支各自捕获坐标（Start：RunStore::new
// 返回的 run_id + payload batch；Resume：latest_run 行），随 outcome 传出或存局部变量，
// 不在 Suspended 分支重新查库推断。

// Completed / Failed / BudgetExhausted 分支（finish_run 之后）：
questionnaire::invalidate_rounds_on_finish(&deps.db, project_id, /* run_id */ latest.id).await?;

// snapshot_from_call(sc: &SuspendedCall) -> SuspendSnapshot：
//   解析 sc.args.questions[]（text/options/multi_select/question_id），key 缺省回退下标
```

---

## 调用关系

```
LoopOutcome::Suspended ─▶ ensure_rounds_on_suspend ─▶ questionnaire_rounds/items 写入
                                                      ─▶ notify_event(questionnaire_updated)
LoopOutcome::{Completed,Failed,BudgetExhausted} ─▶ invalidate_rounds_on_finish ─▶ NOTIFY
gateway submit（步骤 06）──写 submitted（问卷写侧另一入口在 gateway，本文件不负责）
```

---

## 设计要点

1. **写侧归属 worker**：挂起状态只有 worker 感知，gateway 不碰 Agent 运行时（ARCHITECTURE 依赖方向）。
2. **幂等键 = run_id + tool_use_ids 集合**：job 重试/worker 重放不重复出卷；同 run Agent 二次 ask_user（tool_use_ids 不同）→ 旧轮 superseded、新轮 collecting（ADR-009"重新出卷算新一轮"）。
3. **出卷先于 complete（时序红线）**：幂等 ensure 使"崩溃在 complete 前 → job 重试 → 重新出卷"形成自愈闭环；出卷与 checkpoint（挂起状态）的一致性因此可恢复，贴合 domain-extra-rule §3 的 HITL 一致性精神。
4. **作废不删数据**：invalidated/superseded 轮次保留——溯源要求全量保留问答（G1）。
5. **SuspendedCall → Snapshot 解引用**：questionnaire.rs 不直接依赖 `agent::session::SuspendedCall`，降低 worker 内耦合、便于单测构造。
6. **NOTIFY 逐轮发**：payload 带 roundId + progress，前端按轮增量刷新（不做 diff）。
7. **轮次状态变更不用事务跨表**：round 与 items 同事务写（一致性），轮次间互不影响各自独立写。
