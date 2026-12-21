//! projects 实体

use sea_orm::entity::prelude::*;

/// 项目表：FDE 工作单元的根聚合
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "projects")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub name: String,
    pub description: String,
    /// 管线模式（ADR-018）：questionnaire=问卷收集（默认）；interview=现场访谈
    pub mode: String,
    /// ASR 说话人角色映射（首问校准产物，None=未校准）：
    /// {"fde": ["用户A"], "customers": ["用户B","用户C"]}
    pub speaker_map: Option<Json>,
    pub created_at: i64,
    pub updated_at: i64,
    /// 软删除标记（毫秒时间戳）
    pub deleted_at: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
