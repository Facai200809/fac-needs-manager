//! agent_run_jobs 实体：队列载体

use sea_orm::entity::prelude::*;

/// job 类型
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    #[sea_orm(string_value = "start")]
    Start,
    #[sea_orm(string_value = "resume")]
    Resume,
    /// 会议纪要总结 job（payload {fragmentId}，ADR-017 决策 2）
    #[sea_orm(string_value = "summarize")]
    Summarize,
    /// 产品原型生成 job（ADR-021）：payload {baselineId, instruction?}——instruction
    /// 恒 None，对话迭代预留字段
    #[sea_orm(string_value = "prototype")]
    Prototype,
}

impl JobKind {
    /// 数据库存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Resume => "resume",
            Self::Summarize => "summarize",
            Self::Prototype => "prototype",
        }
    }
}

/// job 状态
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    #[sea_orm(string_value = "pending")]
    Pending,
    #[sea_orm(string_value = "claimed")]
    Claimed,
    #[sea_orm(string_value = "completed")]
    Completed,
    #[sea_orm(string_value = "failed")]
    Failed,
}

/// 队列表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "agent_run_jobs")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    pub kind: JobKind,
    /// Start 携带 {content, batch}；Resume 携带 {decisions: [{toolUseId, value}]}
    pub payload: Option<Json>,
    pub status: JobStatus,
    pub claimed_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
