//! 迁移 000005：产物登记表（ADR-012）
//!
//! artifacts 表：产物去版本化归属基线——无 version 列（版本语义 = 基线版本），
//! 类型枚举 TEXT + 基线归属 + workspace 相对路径。UNIQUE (baseline_id, artifact_type)
//! 是覆盖语义的物理保证：同基线同类型在库层不可能两行，"重复登记"天然是 UPDATE。
//!
//! 表名用 Alias::new 书写，便于 selfcheck 契约同步（contract_identifier_pattern）自动登记。

use sea_orm_migration::prelude::*;

/// artifacts 建表迁移：产物登记（路径 + 类型两参数，归属活跃基线）
#[derive(sea_orm_migration::sea_orm::DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("artifacts"))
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
                            .not_null(),
                    )
                    // 枚举 snake_case（srs / prd / user_story / use_case_set / acceptance）
                    .col(
                        ColumnDef::new(Alias::new("artifact_type"))
                            .text()
                            .not_null(),
                    )
                    // workspace 内相对路径（artifacts/… 起），机器真源
                    .col(
                        ColumnDef::new(Alias::new("relative_path"))
                            .text()
                            .not_null(),
                    )
                    // 人读展示名（如 需求规格说明书），预览卡片标题用它
                    .col(ColumnDef::new(Alias::new("file_name")).text().not_null())
                    .col(
                        ColumnDef::new(Alias::new("created_at"))
                            .big_integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(Alias::new("updated_at"))
                            .big_integer()
                            .not_null(),
                    )
                    .to_owned(),
            )
            .await?;
        // 覆盖语义的物理保证：同 (基线, 类型) 唯一
        manager
            .create_index(
                Index::create()
                    .name("idx_artifacts_baseline_type")
                    .table(Alias::new("artifacts"))
                    .col(Alias::new("baseline_id"))
                    .col(Alias::new("artifact_type"))
                    .unique()
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_artifacts_project")
                    .table(Alias::new("artifacts"))
                    .col(Alias::new("project_id"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}
