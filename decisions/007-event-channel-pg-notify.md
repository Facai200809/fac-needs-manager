# ADR-007：SSE 事件通道用 PG LISTEN/NOTIFY

- 状态：Accepted
- 日期：2026-11-30

## 背景与问题

worker 产出的事件（run 状态变化、Agent 输出）需要实时送达 gateway 的 SSE。fac-ai-rs 用 Redis Stream 解耦；本系统此前未对该通道做架构决策。

## 决策

v1 事件通道用 PG LISTEN/NOTIFY：worker 侧 `pg_notify('fde_events', 事件信封)`，gateway SSE 经 sqlx `PgListener` 订阅、按 project_id 过滤后转发。历史回放不依赖 NOTIFY——以 chat_messages 表回放为主，NOTIFY 只做实时信号。流式增量不逐 token 通知，按句/段节流聚合。

worker 与 gateway 两层之间以 RunEvent 事件信封解耦；若后续单 NOTIFY 不够（跨 gateway 扇出复杂化），换 Redis Stream 时只动这两层。

### 备选方案对比

| 方案 | 结论 |
|------|------|
| PG LISTEN/NOTIFY（选定） | 复用 PG，不加状态副本组件；实现简单 |
| Redis Stream（fac-ai-rs 方案） | 代码现成，但引入第二状态副本，与组件最少化偏好冲突 |
| 直接 WebSocket 广播服务 | 新增组件，放弃 |

## 理由

1. 与 ADR-003 同思路：PG 一个组件承担状态、队列、事件通道，运维面最小
2. NOTIFY payload 上限 8000B 足够事件信封；大文本以消息表为准，不走通道
3. 信封解耦保留切换面，不锁死演进路径

## 正面后果

- 零新增组件拿到实时 SSE
- 历史回放与实时信号分离，断线补拉语义清晰（Last-Event-ID + 消息表）

## 负面后果与缓解

- token 级通知会打爆 PG → 按句节流聚合，完整文本以消息表为准
- PgListener 连接独占 → 单独维护一条监听连接，与请求池隔离

## 修订记录

| 日期 | 变更 |
|------|------|
| 2026-11-30 | 初次建档 |
