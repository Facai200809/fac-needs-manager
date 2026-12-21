//! agent_runs 实体：run 状态 + checkpoint 载体

use sea_orm::entity::prelude::*;

/// agent run 表（字段对齐 fac-ai-rs 快照语义，便于 store 拷贝改造）
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "agent_runs")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    /// running/waiting/completed/failed/stopped/budget_exhausted
    pub status: String,
    /// 用户输入批次号（checkpoint 坐标）
    pub batch: i32,
    pub turn: i32,
    pub total_turns: i32,
    pub cost_cny: f64,
    /// {"suspendedCalls": [...]}（waiting 态挂起调用清单）
    pub state: Option<Json>,
    pub summary: Option<String>,
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
