//! agent：LLM 循环 + 工具 + HITL checkpoint（自 fac-ai-rs 拷贝裁剪，ADR-002）
//!
//! 已剥离：skills / MCP / memory / compaction 摘要 / 取消令牌 / 多租户；
//! conversation_id → project_id；预算坐标（batch/turn/cost）保留。

pub mod auditor;
pub mod loop_engine;
pub mod prototype_prompt;
pub mod prototype_support;
pub mod provider;
pub mod session;
pub mod store;
pub mod summarizer;
pub mod tools;
pub mod translator;
