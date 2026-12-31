//! baseline_items 实体：变更登记（ADR-011）
//!
//! 每次需求条目写操作（add/modify/retire）在当前 open 基线下自动落一行，
//! 唯一写点在 shared::requirement_domain（写入自动登记，无独立登记通道）。

use sea_orm::entity::prelude::*;

/// 变更操作类型（TEXT 列 snake_case）
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum ChangeOp {
    /// 新增条目
    #[sea_orm(string_value = "add")]
    Add,
    /// 修改条目
    #[sea_orm(string_value = "modify")]
    Modify,
    /// 停用条目（软删）
    #[sea_orm(string_value = "retire")]
    Retire,
}

impl ChangeOp {
    /// 数据库存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Modify => "modify",
            Self::Retire => "retire",
        }
    }
}

/// 变更登记表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "baseline_items")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    pub baseline_id: i64,
    pub requirement_id: i64,
    pub operation: ChangeOp,
    /// 变更缘由（模型写入，来自 payload.rationale）
    pub rationale: String,
    /// modify/retire 时记录条目变更前版本
    pub before_version: Option<i32>,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
