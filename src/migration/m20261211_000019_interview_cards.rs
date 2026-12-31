//! 迁移 000019：访谈题卡状态表（ADR-018 闭合机制修订）
//!
//! interview_question_cards：题卡状态权威（status ask/listen/wrap_up/answered +
//! 可空 answer_summary 答案摘要），闭合由 interview_answer 工具显式写表，
//! answered 不再是读侧推导态。消息历史中的题卡 JSON 不可变（上下文闭环载体），
//! 行经 message_id 关联发出消息（落库点回填，工具层出卡时拿不到消息 id）。
//! 迁移内把既有题卡消息一次性回填入表，保证历史 GET 不断档。
//!
//! 表名/列名用 Alias::new 书写，便于 selfcheck 契约同步自动登记。

use sea_orm_migration::prelude::*;
use sea_orm_migration::sea_orm::{ConnectionTrait, DatabaseBackend, Statement};

/// 访谈题卡状态表迁移：建表 + 旧卡消息回填
#[derive(sea_orm_migration::sea_orm::DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Alias::new("interview_question_cards"))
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
                        ColumnDef::new(Alias::new("message_id"))
                            .big_integer()
                            .null(),
                    )
                    .col(ColumnDef::new(Alias::new("batch")).integer().null())
                    .col(
                        ColumnDef::new(Alias::new("status"))
                            .string_len(16)
                            .not_null(),
                    )
                    .col(ColumnDef::new(Alias::new("main")).text().not_null())
                    .col(ColumnDef::new(Alias::new("follow_ups")).json().not_null())
                    .col(ColumnDef::new(Alias::new("answer_summary")).text().null())
                    .col(
                        ColumnDef::new(Alias::new("created_at"))
                            .big_integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(Alias::new("answered_at"))
                            .big_integer()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("idx_iqc_project_msg")
                    .table(Alias::new("interview_question_cards"))
                    .col(Alias::new("project_id"))
                    .col(Alias::new("message_id"))
                    .if_not_exists()
                    .to_owned(),
            )
            .await?;
        backfill_from_messages(manager).await
    }
}

/// 旧卡回填：chat_messages 中 role=tool 的 question_card 消息逐行解析入表
/// （status 原样，answer_summary NULL——历史卡无闭合语义，一律视为未闭合）
async fn backfill_from_messages(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    let db = manager.get_connection();
    let rows = db
        .query_all_raw(Statement::from_string(
            DatabaseBackend::Postgres,
            "SELECT id, project_id, batch, content::text AS content_text \
             FROM chat_messages WHERE role = 'tool'",
        ))
        .await?;
    let mut backfilled = 0u32;
    for row in rows {
        let msg_id: i64 = row.try_get("", "id")?;
        let project_id: i64 = row.try_get("", "project_id")?;
        let batch: Option<i32> = row.try_get("", "batch")?;
        let content_text: String = row.try_get("", "content_text")?;
        let Ok(content) = serde_json::from_str::<serde_json::Value>(&content_text) else {
            continue;
        };
        let Some(card) = crate::shared::interview_domain::parse_question_card(&content) else {
            continue;
        };
        let follow_ups = serde_json::to_value(&card.follow_ups)
            .map_err(|e| DbErr::Custom(format!("follow_ups 序列化失败: {e}")))?;
        db.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO interview_question_cards \
             (id, project_id, message_id, batch, status, main, follow_ups, answer_summary, created_at, answered_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, NULL, $8, NULL)",
            [
                crate::shared::models::base::next_id().into(),
                project_id.into(),
                msg_id.into(),
                batch.into(),
                card.status.as_str().into(),
                card.main.into(),
                follow_ups.into(),
                card.created_at.into(),
            ],
        ))
        .await?;
        backfilled += 1;
    }
    if backfilled > 0 {
        tracing::info!(backfilled, "题卡历史已回填入 interview_question_cards");
    }
    Ok(())
}
