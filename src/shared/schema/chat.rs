//! 对话消息结构（对齐 fac-ai-rs 消息语义，agent 侧统一载体）
//!
//! 与实体 `crate::shared::models::chat_message` 职责分离：本模块是内存 / LLM
//! 上下文 / JSON 落库（content 列）共用的结构化消息。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 消息角色（内存侧，与实体枚举一一对应）
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    System,
    User,
    Assistant,
    Tool,
}

/// 工具调用描述（LLM 分配的调用 ID + 工具名 + 参数）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Value,
}

/// 结构化答复项（answer 块元素）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AnswerItem {
    /// 引用 ask_user args.questions[].question_id（缺省时为数组下标字符串）
    pub question_id: String,
    /// 用户答案（点选选项文本或自由输入）
    pub answer: String,
}

/// 消息内容块（tagged 序列化，content 列直接存数组）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    Reasoning {
        reasoning: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        is_error: bool,
        /// true 表示该结果触发了 HITL 挂起（ask_user），等待用户决策
        suspended: bool,
    },
    /// 用户对 ask_user 的结构化答复（batch=None 落库，不进 LLM 上下文；
    /// LLM 侧经 Resume 注入的 tool_result 获得同样信息）
    Answer {
        /// [{questionId, answer}]
        answers: Vec<AnswerItem>,
        /// 可读文本（"问题：答案" 多行），调试与兜底渲染用
        text: String,
    },
}

impl ContentBlock {
    /// 文本块
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    /// 工具使用块
    pub fn tool_use(id: impl Into<String>, name: impl Into<String>, input: Value) -> Self {
        Self::ToolUse {
            id: id.into(),
            name: name.into(),
            input,
        }
    }

    /// 成功的工具结果块
    pub fn tool_result_ok(tool_use_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self::ToolResult {
            tool_use_id: tool_use_id.into(),
            content: content.into(),
            is_error: false,
            suspended: false,
        }
    }

    /// 失败的工具结果块
    pub fn tool_result_error(tool_use_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self::ToolResult {
            tool_use_id: tool_use_id.into(),
            content: content.into(),
            is_error: true,
            suspended: false,
        }
    }

    /// 触发挂起的工具结果块（ask_user）
    pub fn tool_result_suspend(tool_use_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self::ToolResult {
            tool_use_id: tool_use_id.into(),
            content: content.into(),
            is_error: false,
            suspended: true,
        }
    }
}

/// 结构化消息（batch/turn 为 checkpoint 坐标）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Message {
    pub role: MessageRole,
    pub content: Vec<ContentBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<i32>,
}

impl Message {
    /// 用户文本消息
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: MessageRole::User,
            content: vec![ContentBlock::text(text)],
            batch: None,
            turn: None,
        }
    }

    /// 系统提示消息
    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: MessageRole::System,
            content: vec![ContentBlock::text(text)],
            batch: None,
            turn: None,
        }
    }

    /// 助手文本消息
    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: MessageRole::Assistant,
            content: vec![ContentBlock::text(text)],
            batch: None,
            turn: None,
        }
    }

    /// 追加 checkpoint 坐标
    pub fn with_coord(mut self, batch: Option<i32>, turn: Option<i32>) -> Self {
        self.batch = batch;
        self.turn = turn;
        self
    }

    /// 提取全部 Text 块文本（合并）
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// 对话历史（run 内消息的有序集合）
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ConversationHistory {
    pub messages: Vec<Message>,
}

impl ConversationHistory {
    /// 空历史
    pub fn new() -> Self {
        Self::default()
    }

    /// 由消息列表构建
    pub fn from_messages(messages: Vec<Message>) -> Self {
        Self { messages }
    }

    /// 追加消息
    pub fn push(&mut self, message: Message) {
        self.messages.push(message);
    }

    /// 只读遍历
    pub fn iter(&self) -> impl Iterator<Item = &Message> {
        self.messages.iter()
    }

    /// 消息数
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// 是否为空
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }
}
