# 步骤 3：同项目 run 严格串行——claim 互斥 SQL

> 文件：`src/shared/queue.rs` · `src/test/worker/queue_serialization.rs`（新）
> 依赖：无（可与步骤 02 / 04 并行）

---

## 目标

同项目同一时刻至多一个 job 在执行（即至多一个 run 在 running）：claim 时排除"同项目已有 claimed job"的候选，新输入 job 自然排队，不打断 running run。waiting run 无 claimed job，不受互斥影响。

---

## 模块结构

```
shared/queue.rs   ← 唯一队列 SQL 豁免点（domain-extra-rule §1），claim 是本步骤唯一改动点
```

---

## 核心定义

```rust
// ── shared/queue.rs：PgJobQueue::claim 的候选筛选条件改造 ──

// 原 SQL 候选子查询：
//   SELECT id FROM agent_run_jobs WHERE status = 'pending'
//     ORDER BY created_at ASC LIMIT 1 FOR UPDATE SKIP LOCKED
// 改为（增一行互斥条件）：
//   SELECT id FROM agent_run_jobs
//   WHERE status = 'pending'
//     AND project_id NOT IN (
//         SELECT project_id FROM agent_run_jobs WHERE status = 'claimed'
//     )
//   ORDER BY created_at ASC LIMIT 1 FOR UPDATE SKIP LOCKED
```

`reclaim_stale` 不动：claimed 超时回收本来就解除互斥，无需改。

---

## 调用关系

```
worker run_loop ──► queue.claim()
                      ├─ 同项目有 claimed job → 跳过该项目候选（job 留 pending，下轮再试）
                      └─ 无 → 正常 claim（FIFO）
gateway enqueue（Start/Resume/Summarize）不变——排队语义全部收口在 claim 侧
```

---

## 设计要点

1. **串行闸口唯一化到 claim**：gateway 入队侧不判断 run 状态（保持现有"提交时判定"逻辑），队列消费侧物理保证互斥——单点实现、跨多 worker 进程也成立（DB 行级判定），不引入 worker 内存锁（多 worker 部署时失效）。
2. **candidate 粒度是 job 不是 run**：Summarize 与 Start/Resume 同表同状态机，互斥天然覆盖"总结期间不开 run、run 期间不总结"，正是 ADR-017 决策 6 的语义。
3. **性能**：子查询走 agent_run_jobs.status 过滤（claimed 行数 = 并发上限级别，量级极小）；每次 claim 多一个子查询，poll 间隔 500ms 场景下可忽略。
4. **公平性**：FIFO 顺序保留；同项目 job 积压时按 created_at 依次消费，天然实现 ADR-017 负面后果里的"排队"。积压片段合并消费（多片段一次 run）不在本期范围，靠纪要压缩视图 + 片段间隔（2 分钟）自然消化。
