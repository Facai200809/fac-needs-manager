//! 工具接口与注册表（对齐 fac-ai-rs ToolContext 模式）
//!
//! v1 十件：parse_document / workspace_files / ask_user + 基线体系四件
//! （baseline_create / baseline_query / requirement_query / requirement_write，ADR-013）
//! + artifact_registry（ADR-012）+ baseline_seal（ADR-015 修订，闭合工具内联审计）
//! + questionnaire_answer（ADR-017，会议内容代答闭合）。
//!
//! interview 模式七件（ADR-018 决策 2 + 闭合机制修订 + ADR-019 决策 1 修订）：
//! interview_question / interview_answer / requirement_write / requirement_query /
//! workspace_files + ask_user / baseline_seal（定稿收口全模式统一，ADR-019）。
//!
//! prototype 模式双件（ADR-021 + ADR-024）：workspace_files + prototype_build——
//! 无 ask_user（无 HITL 一次性跑完）、无 db 类工具（输入已装配进提示词，登记由
//! worker 收口）；构建报错经 prototype_build error 结果回喂模型形成修复回环。
//!
//! 后续加工具只在此注册。
//!

pub mod artifact_registry;
pub mod ask_user;
pub mod baseline_create;
pub mod baseline_query;
pub mod baseline_seal;
pub mod interview_answer;
pub mod interview_question;
pub mod parse_document;
pub mod prototype_build;
pub mod questionnaire_answer;
pub mod requirement_query;
pub mod requirement_write;
pub mod workspace_files;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::agent::prototype_support::PrototypeBuildCfg;

/// 工具规格（供 LLM 的 name/description/input_schema）
#[derive(Clone, Debug)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// 工具执行结果（LoopEngine 转为 ContentBlock::ToolResult 落对话）
#[derive(Clone, Debug)]
pub struct ToolResult {
    pub content: String,
    pub is_error: bool,
    /// true 表示触发了 HITL 挂起（ask_user）
    pub suspended: bool,
}

impl ToolResult {
    /// 成功结果
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
            suspended: false,
        }
    }

    /// 失败结果
    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
            suspended: false,
        }
    }

    /// 挂起结果（ask_user 专用）
    pub fn suspend(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
            suspended: true,
        }
    }
}

/// 工具执行上下文（只发派生根，工具内禁止自拼路径——domain-extra-rule §2；
/// 工具内禁止自建库连接，一律经 ctx.db——与 workspace 派生根同哲学）
#[derive(Clone)]
pub struct ToolContext {
    pub session_id: String,
    pub project_id: i64,
    /// WorkspaceFs 派生的项目根
    pub workspace: PathBuf,
    pub batch: usize,
    pub turn: usize,
    /// 基线体系工具需要库访问（None = 未注入，纯内存场景如单测；db 类工具返回错误结果）
    pub db: Option<sea_orm::DatabaseConnection>,
    /// 当前 run id（审计溯源用；None = 未注入，如纯内存单测）
    pub run_id: Option<i64>,
    /// LLM 解析器（baseline_seal 工具内联审计用；None = 未注入，审计类工具返回错误结果）
    pub llm: Option<Arc<crate::agent::provider::LlmResolver>>,
    /// 构建配置（prototype_build 用；None = 未注入，工具返回 error 结果——纯内存单测场景）
    pub prototype_build: Option<PrototypeBuildCfg>,
}

impl ToolContext {
    /// 取库连接（未注入时给出可行动的错误提示）
    pub fn db(&self) -> Result<&sea_orm::DatabaseConnection, String> {
        self.db
            .as_ref()
            .ok_or_else(|| "数据库连接未注入（ToolContext.db），基线体系工具不可用".to_string())
    }

    /// 取 run id（审计溯源）
    pub fn run_id(&self) -> Result<i64, String> {
        self.run_id
            .ok_or_else(|| "run_id 未注入（ToolContext.run_id），审计类工具不可用".to_string())
    }

    /// 取 LLM 解析器（工具内联审计）
    pub fn llm(&self) -> Result<&crate::agent::provider::LlmResolver, String> {
        self.llm
            .as_deref()
            .ok_or_else(|| "LLM 解析器未注入（ToolContext.llm），审计类工具不可用".to_string())
    }

    /// 取构建配置（prototype_build 工具用；未注入时给出可行动的错误提示）
    pub fn prototype_build(&self) -> Result<&PrototypeBuildCfg, String> {
        self.prototype_build.as_ref().ok_or_else(|| {
            "构建配置未注入（ToolContext.prototype_build），prototype_build 工具不可用".to_string()
        })
    }
}

/// 工具 trait
#[async_trait]
pub trait Tool: Send + Sync {
    /// 工具规格（供 LLM）
    fn spec(&self) -> ToolSpec;
    /// 执行工具
    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult;
}

/// 工具注册表（name → 实现）
#[derive(Clone)]
pub struct ToolRegistry {
    tools: HashMap<String, Arc<dyn Tool>>,
}

impl ToolRegistry {
    /// v1 默认注册表：三通用工具 + 基线体系四件（ADR-013）+ 产物登记（ADR-012）
    /// + 基线闭合（ADR-015 修订）+ 问卷代答闭合（ADR-017）
    pub fn v1() -> Self {
        Self::from_list(vec![
            Arc::new(parse_document::ParseDocument),
            Arc::new(workspace_files::WorkspaceFiles),
            Arc::new(ask_user::AskUser),
            Arc::new(baseline_create::BaselineCreate),
            Arc::new(baseline_query::BaselineQuery),
            Arc::new(requirement_query::RequirementQuery),
            Arc::new(requirement_write::RequirementWrite),
            Arc::new(artifact_registry::ArtifactRegistry),
            Arc::new(baseline_seal::BaselineSeal),
            Arc::new(questionnaire_answer::QuestionnaireAnswer),
        ])
    }

    /// interview 模式 registry（ADR-018 决策 2 + 闭合机制修订 + ADR-019 决策 1 修订）：
    /// 移出 baseline_create/baseline_query 等收口类工具——开周期不是模型权
    /// （open 基线由项目创建时 ensure_initial_baseline 预置）；artifact_registry
    /// 补挂（ADR-019 决策 1 修订 2026-12-15）：baseline_seal 产物守卫要求五类
    /// 登记齐才能定稿，无登记工具即死锁；interview_answer 是题卡唯一闭合口
    /// （问卷 questionnaire_answer 同款）。
    /// ask_user + baseline_seal 全模式统一挂载：定稿唯一收口 = 对话 run 调
    /// baseline_seal 工具（确认卷守卫查 questionnaire_round，mode 无关）
    pub fn interview() -> Self {
        Self::from_list(vec![
            Arc::new(interview_question::InterviewQuestion),
            Arc::new(interview_answer::InterviewAnswer),
            Arc::new(requirement_write::RequirementWrite),
            Arc::new(requirement_query::RequirementQuery),
            Arc::new(workspace_files::WorkspaceFiles),
            Arc::new(artifact_registry::ArtifactRegistry),
            Arc::new(ask_user::AskUser),
            Arc::new(baseline_seal::BaselineSeal),
        ])
    }

    /// prototype 模式（ADR-021 + ADR-024）：workspace_files + prototype_build 双件；
    /// 无 ask_user（无 HITL 一次性跑完）、无 db 类工具（输入已装配进提示词，
    /// 登记由 worker 收口）；构建报错经 error 结果回喂形成修复回环
    pub fn prototype() -> Self {
        Self::from_list(vec![
            Arc::new(workspace_files::WorkspaceFiles),
            Arc::new(prototype_build::PrototypeBuild),
        ])
    }

    /// 由工具列表构建
    pub fn from_list(tools: Vec<Arc<dyn Tool>>) -> Self {
        Self {
            tools: tools.into_iter().map(|t| (t.spec().name, t)).collect(),
        }
    }

    /// 按 name 查找工具
    pub fn get(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.tools.get(name)
    }

    /// 全部工具规格（注入 LLM）
    pub fn specs(&self) -> Vec<ToolSpec> {
        self.tools.values().map(|t| t.spec()).collect()
    }
}
