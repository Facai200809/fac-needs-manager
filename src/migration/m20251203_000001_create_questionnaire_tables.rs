//! 迁移 000003：创建问卷双表（TEXT 列存枚举，create table if not exists 幂等）
//!
//! questionnaire_rounds（轮次）+ questionnaire_items（题目），ADR-009 问答独立存库。

use sea_orm_migration::prelude::*;

/// 建问卷双表与查询索引
#[derive(sea_orm_migration::sea_orm::DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // questionnaire_rounds
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("questionnaire_rounds"))
                    .if_not_exists()
                    .col(ColumnDef::new(Alias::new("id")).big_integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("project_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("run_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("batch")).integer().not_null())
                    .col(ColumnDef::new(Alias::new("turn")).integer())
                    .col(ColumnDef::new(Alias::new("summary")).text())
                    .col(ColumnDef::new(Alias::new("status")).text().not_null())
                    .col(ColumnDef::new(Alias::new("tool_use_ids")).json().not_null())
                    .col(ColumnDef::new(Alias::new("created_at")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("submitted_at")).big_integer())
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_rounds_project")
                    .table(Alias::new("questionnaire_rounds"))
                    .col(Alias::new("project_id"))
                    .col(Alias::new("created_at"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_rounds_run")
                    .table(Alias::new("questionnaire_rounds"))
                    .col(Alias::new("run_id"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        // questionnaire_items
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("questionnaire_items"))
                    .if_not_exists()
                    .col(ColumnDef::new(Alias::new("id")).big_integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("round_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("project_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("question_key")).text().not_null())
                    .col(ColumnDef::new(Alias::new("sort_order")).integer().not_null())
                    .col(ColumnDef::new(Alias::new("question")).text().not_null())
                    .col(ColumnDef::new(Alias::new("options")).json())
                    .col(ColumnDef::new(Alias::new("multi_select")).boolean().not_null().default(false))
                    .col(ColumnDef::new(Alias::new("answer")).text())
                    .col(ColumnDef::new(Alias::new("answer_text")).text())
                    .col(ColumnDef::new(Alias::new("status")).text().not_null().default("unanswered"))
                    .col(ColumnDef::new(Alias::new("created_at")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("answered_at")).big_integer())
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_items_round")
                    .table(Alias::new("questionnaire_items"))
                    .col(Alias::new("round_id"))
                    .col(Alias::new("sort_order"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_items_project")
                    .table(Alias::new("questionnaire_items"))
                    .col(Alias::new("project_id"))
                    .col(Alias::new("created_at"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        Ok(())
    }
}
