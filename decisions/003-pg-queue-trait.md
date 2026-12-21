# ADR-003：PG 队列 + queue trait 抽象

- 状态：Accepted
- 日期：2026-11-30

## 背景与问题

gateway 与 worker 解耦需要任务队列。原设想 PG 队列或 Redis 队列，暂不考虑 MQ（太重），但要求后期写适配器即可平滑切 MQ。

## 决策

- 队列第一天就用 PG：`UPDATE ... FOR UPDATE SKIP LOCKED` 原子 claim，多 worker 安全
- 队列操作全部收敛到 shared 定义的 queue trait（enqueue / claim / complete / fail），PG 适配器为首个实现
- v1 单 gateway + N worker：gateway 无状态（会话全在 PG），天然可水平扩容，不提前做 multi-gateway

### 备选方案对比

| 方案 | 结论 |
|------|------|
| PG 队列（选定） | 少一个状态副本组件，事务性与业务数据同库，claim 语义成熟 |
| Redis 队列 | 引入第二状态副本，与"避免多套状态副本"的偏好冲突 |
| 直接上 MQ | v1 过重，运维成本不值 |

## 理由

1. PG 一个组件同时承担状态与队列，运维面最小
2. trait 收敛使切 MQ 时只需新写适配器，gateway/worker 业务代码零改动（配套领域红线：业务代码禁止直写队列 SQL）
3. 本系统吞吐瓶颈在 LLM 往返，PG 队列性能余量充足

## 正面后果

- 组件最少、事务一致（job 状态与业务数据同库可同事务操作）
- 切 MQ 路径清晰且被静态检测保护

## 负面后果与缓解

- PG 轮询有 poll 间隔延迟 → 轮询间隔可调；量级上来前无感
- 超高吞吐下 PG 队列不如 MQ → 届时按 trait 换适配器，属预期演进

## 修订记录

| 日期 | 变更 |
|------|------|
| 2026-11-30 | 初次建档 |
