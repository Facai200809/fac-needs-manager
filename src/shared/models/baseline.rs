//! baselines 实体：需求基线（变更周期容器，ADR-011）
//!
//! status = open（进行中）/ sealed（已定稿）；快照在 seal 事务内冻结，
//! create 时仅落空数组占位（NOT NULL 约束），语义见 shared::baseline_domain。

use sea_orm::entity::prelude::*;

/// 基线状态（TEXT 列 snake_case）
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum BaselineStatus {
    /// 进行中（单一活跃基线）
    #[sea_orm(string_value = "open")]
    Open,
    /// 已定稿（不可再变更）
    #[sea_orm(string_value = "sealed")]
    Sealed,
}

impl BaselineStatus {
    /// 数据库存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Sealed => "sealed",
        }
    }
}

/// 基线表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "baselines")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    pub version_no: i32,
    /// 基线时刻全量未删需求条目（create 时为空数组占位，seal 事务内冻结）
    pub snapshot: Json,
    /// 与上一版 sealed 快照 diff（首个基线为 None）
    pub diff_from: Option<Json>,
    pub status: BaselineStatus,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
