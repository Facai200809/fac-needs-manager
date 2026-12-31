//! 迁移 000007：完整性审计两表（ADR-015）
//!
//! completeness_audits：审计记录（审计原文存档，dimensions 存 JSON 原文，
//! closed_count 冗余供列表直读，status=active/replaced 保留替换链）。
//! gap_items：缺口登记表（partial/blank 项跨轮存活 open → asking → closed，
//! 行级更新承载 close_note 依据）。
//!
//! 表名用 Alias::new 书写，便于 selfcheck 契约同步（contract_identifier_pattern）自动登记。

use sea_orm_migration::prelude::*;

/// 审计记录 / 缺口登记表建表迁移
#[derive(sea_orm_migration::sea_orm::DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("completeness_audits"))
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
                    .col(
                        ColumnDef::new(Alias::new("baseline_id"))
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(Alias::new("run_id"))
                            .big_integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(Alias::new("batch")).integer().not_null())
                    .col(ColumnDef::new(Alias::new("turn")).integer().not_null())
                    .col(ColumnDef::new(Alias::new("dimensions")).json().not_null())
                    .col(
                        ColumnDef::new(Alias::new("closed_count"))
                            .integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(Alias::new("summary")).text().null())
                    .col(ColumnDef::new(Alias::new("status")).text().not_null())
                    .col(
                        ColumnDef::new(Alias::new("created_at"))
                            .big_integer()
                            .not_null(),
                    )
                    .to_owned(),
            )
            .await?;
        // 项目维度列表 + gate 查询（active 基线最新审计）
        manager
            .create_index(
                Index::create()
                    .name("idx_audits_project_created")
                    .table(Alias::new("completeness_audits"))
                    .col(Alias::new("project_id"))
                    .col(Alias::new("created_at"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_audits_baseline_status")
                    .table(Alias::new("completeness_audits"))
                    .col(Alias::new("baseline_id"))
                    .col(Alias::new("status"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(Alias::new("gap_items"))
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
                    .col(
                        ColumnDef::new(Alias::new("baseline_id"))
                            .big_integer()
                            .null(),
                    )
                    .col(
                        ColumnDef::new(Alias::new("audit_id"))
                            .big_integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(Alias::new("dimension")).text().not_null())
                    .col(ColumnDef::new(Alias::new("description")).text().not_null())
                    .col(ColumnDef::new(Alias::new("suggestion")).text().not_null())
                    .col(ColumnDef::new(Alias::new("status")).text().not_null())
                    .col(ColumnDef::new(Alias::new("close_note")).text().null())
                    .col(
                        ColumnDef::new(Alias::new("created_at"))
                            .big_integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(Alias::new("closed_at")).big_integer().null())
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_gaps_project_created")
                    .table(Alias::new("gap_items"))
                    .col(Alias::new("project_id"))
                    .col(Alias::new("created_at"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        // gate 查询：未闭合缺口按基线圈定
        manager
            .create_index(
                Index::create()
                    .name("idx_gaps_baseline_status")
                    .table(Alias::new("gap_items"))
                    .col(Alias::new("baseline_id"))
                    .col(Alias::new("status"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        // 产生该缺口的审计记录溯源
        manager
            .create_index(
                Index::create()
                    .name("idx_gaps_audit")
                    .table(Alias::new("gap_items"))
                    .col(Alias::new("audit_id"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}
