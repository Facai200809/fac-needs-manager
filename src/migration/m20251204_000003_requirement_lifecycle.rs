//! 迁移 000008：需求生命周期三态化（ADR-004 修订 / ADR-011 周期物化）
//!
//! requirements 加 baseline_id / origin_id 两列（物化模型：条目挂基线 +
//! 跨周期同一性）；存量 raw/clarifying 兜底刷成 drafted（枚举值收缩不改列
//! 类型——status 是 TEXT 列，真正清理交给用户清库，迁移只保证可执行）。
//!
//! 表名用 Alias::new 书写，便于 selfcheck 契约同步（contract_identifier_pattern）自动登记。

use sea_orm_migration::prelude::*;

/// 需求生命周期迁移：requirements 加 baseline_id / origin_id + 存量兜底回填
#[derive(sea_orm_migration::sea_orm::DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // 1. 加列：DEFAULT 0 避免 NOT NULL 无默认导致加列失败；
        //    0 仅是迁移中间态，应用层 Add 时必写（origin_id = 自身 id）
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("requirements"))
                    .add_column_if_not_exists(
                        ColumnDef::new(Alias::new("baseline_id"))
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("requirements"))
                    .add_column_if_not_exists(
                        ColumnDef::new(Alias::new("origin_id"))
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .to_owned(),
            )
            .await?;

        // 2. 存量兜底回填（测试数据，用户将清库；迁移自身仍须可执行）
        //    origin_id：首行 = 自身 id
        manager
            .get_connection()
            .execute_unprepared(
                "UPDATE requirements SET origin_id = id WHERE origin_id = 0",
            )
            .await?;
        //    status：raw/clarifying 语义已废弃，兜底刷成 drafted
        manager
            .get_connection()
            .execute_unprepared(
                "UPDATE requirements SET status = 'drafted' WHERE status IN ('raw', 'clarifying')",
            )
            .await?;
        //    baseline_id：近似归属项目最新基线（历史条目无精确周期记录，测试数据不值得精确回填）
        manager
            .get_connection()
            .execute_unprepared(
                "UPDATE requirements r SET baseline_id = (
                    SELECT b.id FROM baselines b WHERE b.project_id = r.project_id
                    ORDER BY b.version_no DESC LIMIT 1)
                 WHERE r.baseline_id = 0",
            )
            .await?;

        // 3. 约束不删不加：status 为 TEXT 列，枚举值收缩只动 Rust 侧变体
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // status 值不回填——raw/clarifying 语义已废弃，无回填目标
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("requirements"))
                    .drop_column(Alias::new("baseline_id"))
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("requirements"))
                    .drop_column(Alias::new("origin_id"))
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}
