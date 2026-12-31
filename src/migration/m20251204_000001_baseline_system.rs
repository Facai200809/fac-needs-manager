//! 迁移 000004：需求基线体系（ADR-011）
//!
//! baselines 清空存量测试数据并加 status 列；新建 baseline_items 变更登记表；
//! requirements 加 deleted_at（retire 软删）；questionnaire_rounds 加 purpose /
//! baseline_id（定稿确认卷语义，见 005 计划 README 设计语义 2/5 步骤设计要点 2）。
//!
//! 表名用 Alias::new 书写，便于 selfcheck 契约同步（contract_identifier_pattern）自动登记。

use sea_orm_migration::prelude::*;

/// 基线体系迁移：baselines 加列 + baseline_items 建表 + requirements/rounds 加列
#[derive(sea_orm_migration::sea_orm::DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. baselines：存量行全部来自单元测试（无真实资产），清空而非回填——
        //    回填 sealed 会引入"来历不明"的快照，污染首次定稿前的对账
        manager
            .get_connection()
            .execute_unprepared("DELETE FROM baselines")
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("baselines"))
                    .add_column_if_not_exists(
                        ColumnDef::new(Alias::new("status"))
                            .text()
                            .not_null()
                            .default("open"),
                    )
                    .to_owned(),
            )
            .await?;

        // 2. baseline_items：变更登记（写入自动登记，ADR-011/013）
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("baseline_items"))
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
                    .col(
                        ColumnDef::new(Alias::new("requirement_id"))
                            .big_integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(Alias::new("operation")).text().not_null())
                    .col(ColumnDef::new(Alias::new("rationale")).text().not_null())
                    .col(ColumnDef::new(Alias::new("before_version")).integer())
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
                    .name("idx_baseline_items_baseline")
                    .table(Alias::new("baseline_items"))
                    .col(Alias::new("baseline_id"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;

        // 3. requirements：retire 软删列（不扩状态机，保持 ADR-004 语义纯净）
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("requirements"))
                    .add_column_if_not_exists(
                        ColumnDef::new(Alias::new("deleted_at")).big_integer(),
                    )
                    .to_owned(),
            )
            .await?;

        // 4. questionnaire_rounds：purpose（ask / baseline_seal）+ baseline_id
        //    （仅定稿确认卷填写，seal 按 round.baseline_id 执行，不解析答卷文本）
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("questionnaire_rounds"))
                    .add_column_if_not_exists(
                        ColumnDef::new(Alias::new("purpose"))
                            .text()
                            .not_null()
                            .default("ask"),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("questionnaire_rounds"))
                    .add_column_if_not_exists(
                        ColumnDef::new(Alias::new("baseline_id")).big_integer(),
                    )
                    .to_owned(),
            )
            .await?;

        Ok(())
    }
}
