//! 迁移 000009：会议片段表 + 问卷题目答案来源列（ADR-017 安卓云会议接入）
//!
//! meeting_fragments：ASR 转写片段上行落库（content 全量保留溯源，summary 为
//! 纪要总结产物），(project_id, seq) 索引服务"项目内取 max+1"与按序对账。
//! questionnaire_items.answer_source：答案来源标记（user/meeting），NULL =
//! 旧数据（迁移前无来源语义）；值域校验收口在领域服务层，不加 CHECK 列约束。
//!
//! 表名/列名用 Alias::new 书写，便于 selfcheck 契约同步自动登记。

use sea_orm_migration::prelude::*;

/// 会议片段表建表 + 答案来源列迁移
#[derive(sea_orm_migration::sea_orm::DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("meeting_fragments"))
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
                    .col(ColumnDef::new(Alias::new("content")).text().not_null())
                    .col(ColumnDef::new(Alias::new("summary")).text().null())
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
                    .name("idx_meeting_fragments_project")
                    .table(Alias::new("meeting_fragments"))
                    .col(Alias::new("project_id"))
                    .col(Alias::new("seq"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("questionnaire_items"))
                    .add_column(
                        ColumnDef::new(Alias::new("answer_source"))
                            .string_len(16)
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}
