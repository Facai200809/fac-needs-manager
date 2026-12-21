//! 迁移 000008：问卷题目 display 三列（ADR-016 人话化翻译流水线）
//!
//! questionnaire_items 增加人话版题面/选项/答案三列（全部可空）：
//! - display_question：翻译者产物的人话版题面（NULL=未翻译/回退）
//! - display_options：人话版选项，**前缀下标与前 N 项原版 options 一一对应**
//!   （提交侧零 LLM 直映射的结构前提），末尾可多一项「你帮我定」逃生选项
//! - display_answer：用户实际看到/点选的答案文本（用户提交原文，回显用）
//!
//! 翻译是增强层：回退原版时三列保持 NULL，读取侧按 fallback 处理；
//! 旧轮次三列为 NULL，无需数据迁移。
//!
//! 表名/列名用 Alias::new 书写，便于 selfcheck 契约同步自动登记。

use sea_orm_migration::prelude::*;

/// 问卷题目表加 display 三列迁移
#[derive(sea_orm_migration::sea_orm::DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Alias::new("questionnaire_items"))
                    .add_column(ColumnDef::new(Alias::new("display_question")).text().null())
                    .add_column(ColumnDef::new(Alias::new("display_options")).json().null())
                    .add_column(ColumnDef::new(Alias::new("display_answer")).text().null())
                    .to_owned(),
            )
            .await?;
        Ok(())
    }
}
