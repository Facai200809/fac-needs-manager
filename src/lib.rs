//! FDE 需求管理后端（第一阶段骨架）
//!
//! 模块划分与依赖方向（见 ARCHITECTURE.md）：
//! - `shared`：实体 / DTO / 领域服务 / 队列 trait / 文件与解析白名单
//! - `agent`：LLM 循环 + 工具 + HITL checkpoint
//! - `worker`：job 消费与 run 调度
//! - `gateway`：REST API + SSE
//!
//! 依赖方向红线：agent→shared，worker→{agent, shared}，gateway→shared，反向禁止。

pub mod agent;
pub mod gateway;
pub mod migration;
pub mod shared;
pub mod worker;

#[cfg(test)]
pub mod test;
