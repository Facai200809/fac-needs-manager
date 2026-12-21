# 步骤 04：queue trait 与 PG 适配器

> 文件：`src/shared/queue.rs`
> 依赖：[步骤 02](./02-models-migrations.md)（agent_run_jobs 实体）

---

## 目标

队列操作收敛为 shared 内的 trait，PG 适配器为首个实现；业务代码此后只能经 trait 操作队列。

---

## 模块结构

```
src/shared/queue.rs    JobQueue trait + PgJobQueue 适配器（拷贝改造 fac-ai-rs src/worker/job.rs）
```

---

## 核心定义

```rust
// 对齐 fac-ai-rs：UPDATE ... FOR UPDATE SKIP LOCKED 原子 claim（唯一允许出现该 SQL 的位置）
#[async_trait]
pub trait JobQueue: Send + Sync {
    async fn enqueue(&self, job: NewJob) -> anyhow::Result<AgentRunJobModel>;
    async fn claim(&self) -> anyhow::Result<Option<AgentRunJobModel>>;
    async fn complete(&self, job_id: i64) -> anyhow::Result<()>;
    async fn fail(&self, job_id: i64, reason: &str) -> anyhow::Result<()>;
    /// stale 回收：claimed 超时未完成的 job 重新置 pending（崩溃恢复）
    async fn reclaim_stale(&self, older_than_ms: i64) -> anyhow::Result<u64>;
}

pub struct NewJob { pub project_id: i64, pub kind: JobKind, pub payload: Option<Json> }

pub struct PgJobQueue { db: DatabaseConnection }

impl JobQueue for PgJobQueue { /* claim/complete/fail/reclaim：SQL 均在本 impl 内 */ }
```

---

## 调用关系

```
gateway(入队 Start/Resume) ──► dyn JobQueue ──► PgJobQueue ──► agent_run_jobs 表
worker(消费循环)            ──► dyn JobQueue ──► PgJobQueue ──► agent_run_jobs 表
```

---

## 设计要点

1. **SQL 全部收敛进 PgJobQueue impl**：这是 domain-extra-rule §1 的豁免点；gateway/agent 出现队列 SQL 会被静态检测 FAIL 拦截
2. **trait 是切 MQ 的唯一改造面**（ADR-003）：后期写 Redis/MQ 适配器即可，调用方零改动
3. **reclaim_stale 补崩溃恢复**：worker 崩溃后 claimed 卡死的 job 由任一存活 worker 周期回收，与 checkpoint 恢复共同保证 run 不丢

---

## 测试清单（src/test/shared/）

- `queue_claim.rs`：多协程并发 claim 不重复（SKIP LOCKED）/ complete / fail / stale 回收
