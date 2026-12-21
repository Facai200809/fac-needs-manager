# ADR-002：HITL 中断恢复核心复用 fac-ai-rs

Supersedes: 无
- 状态：Accepted
- 日期：2026-11-30

## 背景与问题

全 Rust 方案下，HITL 中断恢复（Agent 运行中需用户输入时挂起，状态持久化 PG，用户回复后断点续跑，崩溃可恢复）是主要自研成本。用户在既有项目 fac-ai-rs（~/workspace/rust/fac-ai-rs）中已实现并验证过该机制。

## 决策

拷贝 fac-ai-rs 核心文件进本仓库复用，不做 crate 抽取、不跨仓引用：

| 模块 | 位置（fac-ai-rs） | 复用方式 |
|------|------|------|
| HITL 状态表示 | src/agent/session.rs（RunStatus::Waiting / SuspendedCall） | 原样搬 |
| checkpoint 持久化/恢复 | src/agent/store.rs（CheckpointDelta / CheckpointRestore） | 原样搬 |
| 运行循环主干 | src/agent/loop_engine.rs（run / resume） | 搬主干，剥离钩子 |
| PG 队列 | src/worker/job.rs（SKIP LOCKED claim） | 原样搬 |
| Worker 主循环 | src/worker/mod.rs（轮询 + 并发控制） | 原样搬 |

剥离项：skills 系统、MCP、记忆、REPL、多租户、取消令牌等无关钩子，删干净不留注释尸体。领域语境 conversation_id → project。

## 理由

1. 该实现在生产项目验证过，质量高（事务边界、崩溃恢复、坐标投影均已踩坑）
2. 拷贝优于抽 crate：fac-ai-rs 是运行中系统，抽 crate 牵连太大
3. 保持单 crate 同构布局，拷贝的 import 路径零改动

## 正面后果

- 最大自研风险直接消除，ADR-001 的主要代价被对冲
- 复制文件与原仓结构对应，便于后续比对同步

## 负面后果与缓解

- 两仓代码漂移 → coding-rule 要求保持结构对应关系；本系统场景更简单（无压缩摘要/记忆），可裁剪

## 修订记录

| 日期 | 变更 |
|------|------|
| 2026-11-30 | 初次建档 |
