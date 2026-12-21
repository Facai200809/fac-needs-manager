//! shared：全 crate 共享层
//!
//! 唯一 env 读取点（config）、唯一 fs 入口（workspace_fs）、唯一解析入口（parser）、
//! 唯一队列 SQL 出口（queue::PgJobQueue）与领域状态机（state）都在此模块。
//! 基线生命周期唯一入口（baseline_domain）与条目写唯一入口（requirement_domain）
//! 亦归口于此（ADR-011/013）。

pub mod artifact_domain;
pub mod audit_domain;
pub mod baseline_domain;
pub mod config;
pub mod events;
pub mod interview_domain;
pub mod llm;
pub mod models;
pub mod parser;
pub mod queue;
pub mod questionnaire_domain;
pub mod requirement_domain;
pub mod schema;
pub mod state;
pub mod workspace_fs;
