//! recording_chunks 实体：录音 chunk manifest（ADR-018 决策 3）
//!
//! file_path 存 workspace 内相对路径（recordings/{seq:03}.webm），落盘仍经
//! WorkspaceFs（domain 红线 §2）——表只做 manifest 查表跳转，不承担存储职责。
//! (project_id, seq) 唯一：chunk 级重传幂等（同 seq 覆盖文件与 manifest 行）。

use sea_orm::entity::prelude::*;

/// 录音 chunk manifest 表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "recording_chunks")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    /// 项目内 chunk 序号（1 起，顺序落盘）
    pub seq: i32,
    /// chunk 起始秒（相对录音起点）
    pub start_sec: i32,
    /// chunk 结束秒
    pub end_sec: i32,
    /// workspace 内相对路径（recordings/{seq:03}.webm），经 WorkspaceFs 读写
    pub file_path: String,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
