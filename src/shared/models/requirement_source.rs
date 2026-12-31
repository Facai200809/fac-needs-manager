//! requirement_sources 实体：追溯链（客户原话留痕）

use sea_orm::entity::prelude::*;

/// 追溯来源类型
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    #[sea_orm(string_value = "message")]
    Message,
    #[sea_orm(string_value = "attachment")]
    Attachment,
    #[sea_orm(string_value = "parser_output")]
    ParserOutput,
    /// 问卷答案（ref_id = 轮次 id，quote = 答案文本；ADR-004 修订）
    #[sea_orm(string_value = "questionnaire")]
    Questionnaire,
    /// 访谈片段（ref_id = meeting_fragments.id，quote = 客户原话摘录；ADR-018，
    /// 录音跳转需定位带时间戳的片段行，message kind 无法承载）
    #[sea_orm(string_value = "fragment")]
    Fragment,
}

impl SourceKind {
    /// 数据库存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Attachment => "attachment",
            Self::ParserOutput => "parser_output",
            Self::Questionnaire => "questionnaire",
            Self::Fragment => "fragment",
        }
    }
}

/// 追溯链表：需求条目可回溯到客户原话/附件
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "requirement_sources")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub requirement_id: i64,
    pub kind: SourceKind,
    /// 消息 ID / 附件 ID
    pub ref_id: i64,
    /// 原话摘录
    pub quote: Option<String>,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
