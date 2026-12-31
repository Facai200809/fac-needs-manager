//! interview_question_cards 实体：访谈题卡状态表（ADR-018 闭合机制修订）
//!
//! 状态权威：题卡消息 JSON 不可变（上下文闭环载体），闭合等状态流转只发生
//! 在本表；行经 message_id 与发出消息关联（message_id 由 LoopEngine 落库点
//! 回填，工具层出卡时消息尚未落库）。

use sea_orm::entity::prelude::*;

/// 题卡状态（TEXT 列 snake_case）：ask/listen/wrap_up 是发出态，answered 是
/// 唯一可达终态（仅 interview_answer 工具可达，与 questionnaire_items 的
/// unanswered→answered 同构）
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum CardStatus {
    #[sea_orm(string_value = "ask")]
    Ask,
    #[sea_orm(string_value = "listen")]
    Listen,
    #[sea_orm(string_value = "wrap_up")]
    WrapUp,
    #[sea_orm(string_value = "answered")]
    Answered,
}

impl CardStatus {
    /// 数据库存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Listen => "listen",
            Self::WrapUp => "wrap_up",
            Self::Answered => "answered",
        }
    }
}

/// 访谈题卡状态表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "interview_question_cards")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    /// 发出该卡的 tool_result 消息 id（落库点回填；崩溃孤儿行允许 NULL）
    pub message_id: Option<i64>,
    /// 发出 run 的批次（溯源）
    pub batch: Option<i32>,
    pub status: CardStatus,
    /// 照读主问题（listen 态为空串）
    pub main: String,
    /// 备用问法字符串数组
    pub follow_ups: Json,
    /// 答案摘要（interview_answer 闭合时写入；answered 态必有，其余 NULL）
    pub answer_summary: Option<String>,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
