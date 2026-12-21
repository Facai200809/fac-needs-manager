//! 迁移 000001：创建八张表（TEXT 列存枚举，create table if not exists）
//!
//! 表名用 Alias::new 书写，便于 selfcheck 契约同步（contract_identifier_pattern）自动登记。

use sea_orm_migration::prelude::*;

/// 单迁移建八表：projects / requirements / clarifications / requirement_sources /
/// baselines / chat_messages / agent_runs / agent_run_jobs
#[derive(sea_orm_migration::sea_orm::DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // projects
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("projects"))
                    .if_not_exists()
                    .col(ColumnDef::new(Alias::new("id")).big_integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("name")).text().not_null())
                    .col(ColumnDef::new(Alias::new("description")).text().not_null())
                    .col(ColumnDef::new(Alias::new("created_at")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("updated_at")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("deleted_at")).big_integer())
                    .to_owned(),
            )
            .await?;

        // requirements
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("requirements"))
                    .if_not_exists()
                    .col(ColumnDef::new(Alias::new("id")).big_integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("project_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("title")).text().not_null())
                    .col(ColumnDef::new(Alias::new("story")).text().not_null())
                    .col(ColumnDef::new(Alias::new("acceptance_criteria")).json().not_null())
                    .col(ColumnDef::new(Alias::new("status")).text().not_null())
                    .col(ColumnDef::new(Alias::new("version")).integer().not_null().default(1))
                    .col(ColumnDef::new(Alias::new("created_at")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("updated_at")).big_integer().not_null())
                    .to_owned(),
            )
            .await?;

        // clarifications
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("clarifications"))
                    .if_not_exists()
                    .col(ColumnDef::new(Alias::new("id")).big_integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("requirement_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("question")).text().not_null())
                    .col(ColumnDef::new(Alias::new("options")).json())
                    .col(ColumnDef::new(Alias::new("answer")).text())
                    .col(ColumnDef::new(Alias::new("status")).text().not_null().default("open"))
                    .col(ColumnDef::new(Alias::new("created_at")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("answered_at")).big_integer())
                    .to_owned(),
            )
            .await?;

        // requirement_sources
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("requirement_sources"))
                    .if_not_exists()
                    .col(ColumnDef::new(Alias::new("id")).big_integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("requirement_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("kind")).text().not_null())
                    .col(ColumnDef::new(Alias::new("ref_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("quote")).text())
                    .col(ColumnDef::new(Alias::new("created_at")).big_integer().not_null())
                    .to_owned(),
            )
            .await?;

        // baselines
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("baselines"))
                    .if_not_exists()
                    .col(ColumnDef::new(Alias::new("id")).big_integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("project_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("version_no")).integer().not_null())
                    .col(ColumnDef::new(Alias::new("snapshot")).json().not_null())
                    .col(ColumnDef::new(Alias::new("diff_from")).json())
                    .col(ColumnDef::new(Alias::new("created_at")).big_integer().not_null())
                    .to_owned(),
            )
            .await?;

        // chat_messages
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("chat_messages"))
                    .if_not_exists()
                    .col(ColumnDef::new(Alias::new("id")).big_integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("project_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("role")).text().not_null())
                    .col(ColumnDef::new(Alias::new("content")).json().not_null())
                    .col(ColumnDef::new(Alias::new("run_id")).big_integer())
                    .col(ColumnDef::new(Alias::new("batch")).integer())
                    .col(ColumnDef::new(Alias::new("turn")).integer())
                    .col(ColumnDef::new(Alias::new("created_at")).big_integer().not_null())
                    .to_owned(),
            )
            .await?;

        // agent_runs
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("agent_runs"))
                    .if_not_exists()
                    .col(ColumnDef::new(Alias::new("id")).big_integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("project_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("status")).text().not_null())
                    .col(ColumnDef::new(Alias::new("batch")).integer().not_null())
                    .col(ColumnDef::new(Alias::new("turn")).integer().not_null().default(0))
                    .col(ColumnDef::new(Alias::new("total_turns")).integer().not_null().default(0))
                    .col(ColumnDef::new(Alias::new("cost_cny")).double().not_null().default(0))
                    .col(ColumnDef::new(Alias::new("state")).json())
                    .col(ColumnDef::new(Alias::new("summary")).text())
                    .col(ColumnDef::new(Alias::new("updated_at")).big_integer().not_null())
                    .to_owned(),
            )
            .await?;

        // agent_run_jobs
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("agent_run_jobs"))
                    .if_not_exists()
                    .col(ColumnDef::new(Alias::new("id")).big_integer().not_null().primary_key())
                    .col(ColumnDef::new(Alias::new("project_id")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("kind")).text().not_null())
                    .col(ColumnDef::new(Alias::new("payload")).json())
                    .col(ColumnDef::new(Alias::new("status")).text().not_null().default("pending"))
                    .col(ColumnDef::new(Alias::new("claimed_at")).big_integer())
                    .col(ColumnDef::new(Alias::new("created_at")).big_integer().not_null())
                    .col(ColumnDef::new(Alias::new("updated_at")).big_integer().not_null())
                    .to_owned(),
            )
            .await?;

        Ok(())
    }
}
