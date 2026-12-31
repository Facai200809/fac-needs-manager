//! requirements 实体：需求条目（状态机载体）

use sea_orm::entity::prelude::*;

/// 需求状态（TEXT 列存储；流转只经 `crate::shared::state::transition`，ADR-004 修订三态）
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum RequirementStatus {
    #[sea_orm(string_value = "drafted")]
    Drafted,
    #[sea_orm(string_value = "confirmed")]
    Confirmed,
    #[sea_orm(string_value = "baselined")]
    Baselined,
}

impl RequirementStatus {
    /// 数据库存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Drafted => "drafted",
            Self::Confirmed => "confirmed",
            Self::Baselined => "baselined",
        }
    }
}

/// 需求条目表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "requirements")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    /// 用户故事（作为/想要/以便）
    pub story: String,
    /// Gherkin 验收标准数组
    pub acceptance_criteria: Json,
    pub status: RequirementStatus,
    /// 快照版本号，内容变更重开时 +1（版本语义 = 内容变更次数 + 1）
    pub version: i32,
    /// 条目归属基线（物化模型：open 基线内的行才可写，ADR-011）
    pub baseline_id: i64,
    /// 跨周期同一性：首行 = 自身 id，副本继承 origin 的 origin_id（ADR-011 copy-on-open）
    pub origin_id: i64,
    /// retire 软删时间戳（None = 存活；快照与看板一律过滤已删条目）
    pub deleted_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
