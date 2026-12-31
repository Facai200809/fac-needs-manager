//! 迁移 000018：访谈模式管线（ADR-018）
//!
//! projects：+mode（管线模式，默认 questionnaire）+speaker_map（ASR 说话人角色
//! 映射，首问校准产物）。meeting_fragments：+start_sec/end_sec/segments 可空列
//! （interview 模式必填，questionnaire 模式保持 NULL——一张表服务两种模式）。
//! recording_chunks：录音 chunk manifest 新表（file_path 存 workspace 相对路径，
//! 表只做查表跳转，落盘仍经 WorkspaceFs）。(project_id, seq) 唯一索引支撑
//! chunk 重传幂等（同 seq 覆盖）。
//!
//! 表名/列名用 Alias::new 书写，便于 selfcheck 契约同步自动登记。

use sea_orm_migration::prelude::*;

/// 访谈模式迁移：projects 扩列 + 片段时间轴扩列 + recording_chunks 建表
#[derive(sea_orm_migration::sea_orm::DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("projects"))
                    .add_column(
                        ColumnDef::new(Alias::new("mode"))
                            .string_len(16)
                            .not_null()
                            .default("questionnaire"),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("projects"))
                    .add_column(ColumnDef::new(Alias::new("speaker_map")).json().null())
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("meeting_fragments"))
                    .add_column(ColumnDef::new(Alias::new("start_sec")).integer().null())
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("meeting_fragments"))
                    .add_column(ColumnDef::new(Alias::new("end_sec")).integer().null())
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("meeting_fragments"))
                    .add_column(ColumnDef::new(Alias::new("segments")).json().null())
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("recording_chunks"))
                    .if_not_exists()
                    .col(
                        ColumnDef::new(Alias::new("id"))
                            .big_integer()
                            .not_null()
                            .primary_key(),
                    )
                    .col(
                        ColumnDef::new(Alias::new("project_id"))
                            .big_integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(Alias::new("seq")).integer().not_null())
                    .col(ColumnDef::new(Alias::new("start_sec")).integer().not_null())
                    .col(ColumnDef::new(Alias::new("end_sec")).integer().not_null())
                    .col(ColumnDef::new(Alias::new("file_path")).text().not_null())
                    .col(
                        ColumnDef::new(Alias::new("created_at"))
                            .big_integer()
                            .not_null(),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_recording_chunks_project_seq")
                    .table(Alias::new("recording_chunks"))
                    .col(Alias::new("project_id"))
                    .col(Alias::new("seq"))
                    .unique()
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}
