//! 迁移清单（sea-orm Migrator）

pub mod m20251130_000001_create_tables;
pub mod m20251130_000002_create_llm_tables;
pub mod m20251203_000001_create_questionnaire_tables;
pub mod m20251204_000001_baseline_system;
pub mod m20251204_000002_artifacts_table;
pub mod m20251204_000003_requirement_lifecycle;
pub mod m20251208_000001_audit_gap_tables;
pub mod m20251209_000001_questionnaire_display_columns;
pub mod m20251210_000001_meeting_fragments;
pub mod m20261211_000018_interview_mode;
pub mod m20261211_000019_interview_cards;

use sea_orm_migration::prelude::*;

/// 迁移器：bin 入口连接后 `Migrator::up(db, None)` 自动建表
pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20251130_000001_create_tables::Migration),
            Box::new(m20251130_000002_create_llm_tables::Migration),
            Box::new(m20251203_000001_create_questionnaire_tables::Migration),
            Box::new(m20251204_000001_baseline_system::Migration),
            Box::new(m20251204_000002_artifacts_table::Migration),
            Box::new(m20251204_000003_requirement_lifecycle::Migration),
            Box::new(m20251208_000001_audit_gap_tables::Migration),
            Box::new(m20251209_000001_questionnaire_display_columns::Migration),
            Box::new(m20251210_000001_meeting_fragments::Migration),
            Box::new(m20261211_000018_interview_mode::Migration),
            Box::new(m20261211_000019_interview_cards::Migration),
        ]
    }
}
