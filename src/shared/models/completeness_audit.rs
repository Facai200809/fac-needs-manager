//! completeness_audits 实体：完整性审计记录（ADR-015）
//!
//! 审计者每次独立调用的产物，batch 收口产生。dimensions 存审计原文 JSON
//! （定稿卷要附原文，结构化消费走 gap_items）；status=active/replaced 而非
//! 删除——审计历史是溯源资产（哪轮审计发现了什么），替换关系保留行。

use sea_orm::entity::prelude::*;

/// 审计记录状态
pub const STATUS_ACTIVE: &str = "active";
pub const STATUS_REPLACED: &str = "replaced";

/// 完整性审计记录表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "completeness_audits")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    /// 无 open 基线时为 None（审计仍可跑，gate 只认挂基线的）
    pub baseline_id: Option<i64>,
    /// 产生该审计的 run
    pub run_id: i64,
    pub batch: i32,
    pub turn: i32,
    /// 七维判定数组原样存档（审计原文）：[{key, status, evidenceIds, gaps}]
    /// 结构化校验由 audit_domain 在写入前完成
    pub dimensions: Json,
    /// closed 维度数（0~7），冗余存储供列表页直读
    pub closed_count: i32,
    /// 审计者一句话总评
    pub summary: Option<String>,
    /// active = 当前生效；replaced = 被同基线更新的审计覆盖
    pub status: String,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
