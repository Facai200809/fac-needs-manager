//! meeting_fragments 实体：安卓云会议 ASR 转写片段（ADR-017）
//!
//! content 是溯源一级依据（全量保留不截断）；summary 为纪要总结产物
//! （None = 待总结 / 总结失败回退前）。纪要文件（workspace 内
//! meeting-minutes.md）是片段小节的累积视图，本表是逐片段真源。

use sea_orm::entity::prelude::*;

/// 会议转写片段表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "meeting_fragments")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    /// 项目内片段序号（1 起，ingest 时取 max+1，与雪花 ID 主键体系一致）
    pub seq: i32,
    /// ASR 转写原文（溯源一级依据，全量保留）
    pub content: String,
    /// 纪要总结产物（None = 待总结 / 失败回退前）
    pub summary: Option<String>,
    /// 片段起始秒（相对录音文件起点；interview 模式必填，溯源跳录音依据）
    pub start_sec: Option<i32>,
    /// 片段结束秒
    pub end_sec: Option<i32>,
    /// 说话人分段：[{"speaker":"用户A","start":12,"end":20,"text":"..."}]
    /// （questionnaire 模式保持 NULL）
    pub segments: Option<Json>,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
