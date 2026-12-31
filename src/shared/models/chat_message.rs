//! chat_messages 实体：对话消息（gateway 落库 / checkpoint 恢复历史 / SSE 回放的统一载体）

use sea_orm::entity::prelude::*;

/// 消息角色（含 Tool——agent 工具结果消息归一存储）
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    #[sea_orm(string_value = "user")]
    User,
    #[sea_orm(string_value = "assistant")]
    Assistant,
    #[sea_orm(string_value = "system")]
    System,
    #[sea_orm(string_value = "tool")]
    Tool,
}

impl MessageRole {
    /// 数据库存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::System => "system",
            Self::Tool => "tool",
        }
    }
}

/// 对话消息表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "chat_messages")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    pub role: MessageRole,
    /// ContentBlock 数组（对齐 `crate::shared::schema::chat` 消息结构）
    pub content: Json,
    /// 关联 agent_runs（Agent 消息归属）
    pub run_id: Option<i64>,
    /// checkpoint 坐标（用户输入 batch 有值；Resume 答复 turn = None、batch = None）
    pub batch: Option<i32>,
    pub turn: Option<i32>,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
