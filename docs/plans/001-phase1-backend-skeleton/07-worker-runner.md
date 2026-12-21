# 步骤 07：worker 消费循环与 run 调度

> 文件：`src/worker/`（mod.rs / queue.rs / runner.rs）
> 依赖：[步骤 04](./04-queue-trait.md)、[05](05-agent-core.md)（可与步骤 06 并行）

---

## 目标

worker 主循环：claim job → 装配 Session → 跑 LoopEngine → 状态回写 → PG NOTIFY 事件，多实例并发安全。

---

## 模块结构

```
src/worker/
├── mod.rs       消费主循环：并发信号量 + 轮询 claim + 周期 reclaim_stale
├── queue.rs     JobQueue 装配（拿 trait 对象；队列 SQL 已在 shared::queue，本文件无 SQL）
└── runner.rs    单个 job 的执行：Start → 新 run；Resume → 恢复续跑；完成/挂起处理 + NOTIFY
```

---

## 核心定义

```rust
// mod.rs
pub async fn run_loop(db: DatabaseConnection, cfg: &AppConfig) -> anyhow::Result<()> {
    /* loop { reclaim_stale(周期) → claim → 有 job 则 spawn(run_one, 并发上限 cfg.worker_concurrency) } */
}

// runner.rs
pub struct RunEvent {                       // 经 PG NOTIFY 推给 gateway SSE（v1 事件通道，见设计要点 1）
    pub project_id: i64,
    pub kind: EventKind,                    // RunStarted / AgentDelta / AgentSuspended / RunFinished / RunFailed
    pub payload: Json,
}

pub async fn run_one(deps: &WorkerDeps, job: AgentRunJobModel) -> anyhow::Result<()> {
    /* match job.kind {
         Start  → 新 Session + LoopEngine::run(user_input)
         Resume → LoopEngine::run(空输入)（consume_and_replay 走恢复路径）
       } → match LoopOutcome { Suspended → persist(waiting)；Completed → persist(completed) }
         → notify_event(RunFinished/AgentSuspended) */
}

// 事件投递：NOTIFY payload 为事件信封（<8000B）；流式增量不逐 token 通知，按句/段节流
fn notify_event(db: &DatabaseConnection, ev: &RunEvent) -> anyhow::Result<()> { /* pg_notify */ }
```

---

## 调用关系

```
mod.rs 消费循环 ─claim─► PgJobQueue ─► runner::run_one
                                          │
                        Start/Resume ─► LoopEngine::run ─► tools（步骤06）
                                          │
                        persist(checkpoint) ─► agent_runs / 消息表
                                          │
                        pg_notify('fde_events', 信封) ─► gateway SSE LISTEN（步骤08）
```

---

## 设计要点

1. **v1 事件通道用 PG LISTEN/NOTIFY**：不加 Redis（ADR-003 同思路：少一个状态副本组件）；历史回放靠消息表，NOTIFY 只做"有新事件"的实时信号。若后续单 NOTIFY 不够（如跨 gateway 扇出复杂化），在 runner 与 sse 之间换 Redis Stream——两层之间以 RunEvent 信封解耦，切换面收敛
2. **并发上限用 tokio Semaphore**：LLM 并发受 worker_concurrency 约束，与 claim 速率解耦
3. **流式增量节流**：token 级 NOTIFY 会打爆 PG，AgentDelta 按句节流聚合；完整文本以消息表为准，SSE 端可容忍粗粒度

---

## 测试清单（src/test/worker/）

- `runner_start.rs`：Start job 全链路（mock provider）→ completed checkpoint + 事件
- `runner_resume.rs`：Resume job → 消费挂起决策 → 续跑到完成
- `run_loop.rs`：并发 claim 不重复 / reclaim_stale 回收僵尸 job
