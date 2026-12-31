//! Session / RunStatus / SuspendedCall（拷贝 fac-ai-rs src/agent/session.rs 裁剪）

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::shared::schema::chat::ConversationHistory;

/// run 运行态（与 agent_runs.status 字符串一一映射）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Running,
    Waiting,
    Done,
}

impl RunStatus {
    /// 数据库状态字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Done => "done",
        }
    }
}

/// HITL 挂起调用（waiting 态存 agent_runs.state.suspendedCalls）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SuspendedCall {
    /// LLM 分配的调用 ID
    pub tool_use_id: String,
    /// v1 只会是 ask_user
    pub tool_name: String,
    /// {questions: [{text, options[]}]}
    pub args: Value,
}

/// run 预算与坐标
#[derive(Debug, Clone)]
pub struct Budget {
    pub max_turns: u32,
    pub turns_used: u32,
    pub max_cost_cny: f64,
    pub cost_used: f64,
}

/// 会话配置
#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub system_prompt: String,
    pub workspace_root: PathBuf,
    pub max_turns: u32,
    pub max_cost_cny: f64,
}

/// 会话：单个 project 的一次（或续跑）agent run 的内存载体
#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub project_id: i64,
    /// 用户输入批次号（checkpoint 坐标，恢复时不归零）
    pub start_batch: i32,
    pub config: SessionConfig,
    pub history: ConversationHistory,
    pub budget: Budget,
    /// WorkspaceFs::open 派生的项目根
    pub workspace: PathBuf,
    pub run_status: RunStatus,
    pub suspended_calls: Vec<SuspendedCall>,
    /// checkpoint 恢复数据（run 入口填充）
    pub restored: Option<crate::agent::store::CheckpointRestore>,
}

impl Session {
    /// 新建会话（新 run 起点）
    pub fn new(project_id: i64, config: SessionConfig, start_batch: i32) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            project_id,
            start_batch,
            history: ConversationHistory::new(),
            budget: Budget {
                max_turns: config.max_turns,
                turns_used: 0,
                max_cost_cny: config.max_cost_cny,
                cost_used: 0.0,
            },
            workspace: crate::shared::workspace_fs::WorkspaceFs::open(
                &config.workspace_root,
                project_id,
            )
            .project_root()
            .to_path_buf(),
            config,
            run_status: RunStatus::Running,
            suspended_calls: Vec::new(),
            restored: None,
        }
    }
}
