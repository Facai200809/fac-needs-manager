//! interview_answer 工具：题卡闭合全路径（ADR-018 闭合机制修订，questionnaire_answer
//! 同款语义——answer 必填非空、终态拒绝 error 可读、闭合不可撤销）

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::agent::tools::interview_answer::InterviewAnswer;
use crate::agent::tools::{Tool, ToolContext};
use crate::shared::models::base::next_id;
use crate::shared::models::interview_question_card::{
    ActiveModel as CardActive, CardStatus, Column as CardColumn, Entity as CardEntity,
};
use crate::test::common::connect_test_db;

/// 活体库上下文
fn ctx(db: &sea_orm::DatabaseConnection, project_id: i64) -> ToolContext {
    ToolContext {
        session_id: "s".to_string(),
        project_id,
        workspace: std::env::temp_dir(),
        batch: 1,
        turn: 1,
        db: Some(db.clone()),
        run_id: Some(next_id()),
        llm: None,
        prototype_build: None,
    }
}

/// 种一张 ask 卡
async fn seed_ask_card(db: &sea_orm::DatabaseConnection, project_id: i64, main: &str) -> i64 {
    CardActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        message_id: Set(Some(next_id())),
        batch: Set(Some(1)),
        status: Set(CardStatus::Ask),
        main: Set(main.to_string()),
        follow_ups: Set(json!([])),
        answer_summary: Set(None),
        created_at: Set(crate::shared::models::base::now_millis()),
        answered_at: Set(None),
    }
    .insert(db)
    .await
    .unwrap_or_else(|e| panic!("种卡: {e}"))
    .id
}

/// 闭合成功：行置 answered + answer_summary/answered_at 落库，返回文案带剩余数
///
/// （08P01 已定根因并修复：sqlx 语句缓存按 SQL 文本键控，字面量 i32/i64 漂移致
/// 缓存命中 Bind 与预编译类型宽度不符。全局已关语句缓存；此处字面量统一 1i64
/// 与工具内 i64 绑定保持一致。详见 docs/plans/020-interview-card-closure/review-report.md）
#[tokio::test]
async fn close_updates_row_with_answer_summary() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let card_id = seed_ask_card(&db, 1, "居民身份怎么确认？").await;
    let card_id2 = seed_ask_card(&db, 1, "数据要保留多久？").await;

    let c = ctx(&db, 1);
    let out = InterviewAnswer
        .call(
            json!({"answers": [
                {"cardId": card_id, "answer": "客户确认用微信授权登录"},
                {"cardId": card_id2, "answer": "档案保留三年"}
            ]}),
            &c,
        )
        .await;
    assert!(!out.is_error, "闭合应成功: {}", out.content);
    assert!(
        out.content.contains("已闭合 2 张"),
        "汇总文案: {}",
        out.content
    );

    let row = CardEntity::find_by_id(card_id)
        .filter(CardColumn::ProjectId.eq(1i64))
        .one(&*db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.status, CardStatus::Answered);
    assert_eq!(
        row.answer_summary.as_deref(),
        Some("客户确认用微信授权登录")
    );
    assert!(row.answered_at.is_some(), "answered_at 落库");
    // 摘要必填非空语义：summary 内容须来自输入（此处为模型带入的答案文本）
    assert!(
        CardEntity::find()
            .filter(CardColumn::ProjectId.eq(1))
            .filter(CardColumn::Status.eq(CardStatus::Ask))
            .all(&*db)
            .await
            .unwrap()
            .is_empty(),
        "两张卡闭合后项目内无剩余 ask 卡"
    );
}

/// answer 缺失/空白 → 整批拒绝（答案摘要必填，不得留空）
#[tokio::test]
async fn blank_answer_rejects_whole_batch() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let card_id = seed_ask_card(&db, 3, "问题").await;

    let missing = InterviewAnswer
        .call(json!({"answers": [{"cardId": card_id}]}), &ctx(&db, 3))
        .await;
    assert!(missing.is_error, "缺 answer 应报错");

    let blank = InterviewAnswer
        .call(
            json!({"answers": [{"cardId": card_id, "answer": "   "}]}),
            &ctx(&db, 3),
        )
        .await;
    assert!(blank.is_error, "answer 全空白应报错");

    // 整批拒绝：卡仍为 ask
    let row = CardEntity::find_by_id(card_id)
        .one(&*db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.status, CardStatus::Ask, "拒绝时不得产生半闭合态");
}

/// cardId 不存在 / 他项目 → 拒绝；重复闭合 → 拒绝（终态不可撤销）
#[tokio::test]
async fn invalid_targets_and_double_close_rejected() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let card_id = seed_ask_card(&db, 4, "问题").await;

    let not_found = InterviewAnswer
        .call(
            json!({"answers": [{"cardId": 111, "answer": "答案"}]}),
            &ctx(&db, 4),
        )
        .await;
    assert!(not_found.is_error, "不存在的卡应拒绝");

    let cross_project = InterviewAnswer
        .call(
            json!({"answers": [{"cardId": card_id, "answer": "答案"}]}),
            &ctx(&db, 999),
        )
        .await;
    assert!(cross_project.is_error, "他项目卡应拒绝");

    let ok = InterviewAnswer
        .call(
            json!({"answers": [{"cardId": card_id, "answer": "答案"}]}),
            &ctx(&db, 4),
        )
        .await;
    assert!(!ok.is_error);

    let again = InterviewAnswer
        .call(
            json!({"answers": [{"cardId": card_id, "answer": "再答一次"}]}),
            &ctx(&db, 4),
        )
        .await;
    assert!(again.is_error, "重复闭合应拒绝（已闭合终态）");
}

/// listen / wrap_up 卡不可闭合（无问题语义 / 结束卡）
#[tokio::test]
async fn listen_and_wrap_up_cards_not_closable() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    for (status, main) in [(CardStatus::Listen, ""), (CardStatus::WrapUp, "收尾文案")] {
        let id = CardActive {
            id: Set(next_id()),
            project_id: Set(5),
            message_id: Set(None),
            batch: Set(Some(1)),
            status: Set(status.clone()),
            main: Set(main.to_string()),
            follow_ups: Set(json!([])),
            answer_summary: Set(None),
            created_at: Set(crate::shared::models::base::now_millis()),
            answered_at: Set(None),
        }
        .insert(&*db)
        .await
        .unwrap()
        .id;
        let out = InterviewAnswer
            .call(
                json!({"answers": [{"cardId": id, "answer": "答案"}]}),
                &ctx(&db, 5),
            )
            .await;
        assert!(out.is_error, "{status:?} 卡不应可闭合");
    }
}

/// 无库注入：error 结果不 panic
#[tokio::test]
async fn missing_db_yields_error_result() {
    let ctx = ToolContext {
        session_id: "s".to_string(),
        project_id: 1,
        workspace: std::env::temp_dir(),
        batch: 1,
        turn: 1,
        db: None,
        run_id: None,
        llm: None,
        prototype_build: None,
    };
    let out = InterviewAnswer
        .call(json!({"answers": [{"cardId": 1, "answer": "答案"}]}), &ctx)
        .await;
    assert!(out.is_error);
}
