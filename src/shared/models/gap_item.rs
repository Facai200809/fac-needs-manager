//! gap_items 实体：缺口登记表（ADR-015 决策 5）
//!
//! 审计产出的 partial/blank 项，跨轮存活：open → asking → closed。
//! 独立成表而非塞在 dimensions 里——缺口要跨轮改状态并带 close_note，
//! 必须有行级更新能力。

use sea_orm::entity::prelude::*;

/// 缺口状态
pub const STATUS_OPEN: &str = "open";
pub const STATUS_ASKING: &str = "asking";
pub const STATUS_CLOSED: &str = "closed";

/// 缺口登记表条目
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "gap_items")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    pub baseline_id: Option<i64>,
    /// 产生该缺口的审计记录
    pub audit_id: i64,
    /// 七维 key（见 audit_domain::AUDIT_DIMENSIONS）
    pub dimension: String,
    /// 缺口描述
    pub description: String,
    /// 建议提问（带快捷选项的文本）
    pub suggestion: String,
    /// open = 待处理；asking = 已发出问卷待答；closed = 已闭合
    pub status: String,
    /// 闭合依据：用户答卷原话 / 窗口②驳回备注 / "后续审计闭合"
    pub close_note: Option<String>,
    pub created_at: i64,
    pub closed_at: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
