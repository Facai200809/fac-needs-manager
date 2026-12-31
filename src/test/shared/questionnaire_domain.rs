//! questionnaire_domain：条目闭合领域服务（ADR-017 决策 3/4）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: src::shared::questionnaire_domain::close_items

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::models::questionnaire_item::{
    ActiveModel as ItemActive, Column as ItemColumn, Entity as ItemEntity, ItemStatus,
};
use crate::shared::models::questionnaire_round::{
    ActiveModel as RoundActive, Entity as RoundEntity, RoundStatus,
};
use crate::shared::questionnaire_domain::{
    AnswerSource, CloseItemsError, ItemClosure, close_items, round_progress_of,
};
use crate::test::common::connect_test_db;

/// 预置：项目 + collecting 轮 + N 道题（key 可配）
async fn seed_round(db: &sea_orm::DatabaseConnection, keys: &[&str]) -> (i64, i64) {
    let now = now_millis();
    let project_id = next_id();
    ProjActive {
        id: Set(project_id),
        name: Set("条目闭合测试".to_string()),
        description: Set(String::new()),
        created_at: Set(now),
        updated_at: Set(now),
        deleted_at: Set(None),
        mode: Set(crate::shared::interview_domain::MODE_QUESTIONNAIRE.to_string()),
        speaker_map: Set(None),
    }
    .insert(db)
    .await
    .expect("建项目");

    let round_id = next_id();
    RoundActive {
        id: Set(round_id),
        project_id: Set(project_id),
        run_id: Set(next_id()),
        batch: Set(1),
        turn: Set(None),
        summary: Set(None),
        status: Set(RoundStatus::Collecting),
        tool_use_ids: Set(json!(["call-x"])),
        purpose: Set(crate::shared::models::questionnaire_round::RoundPurpose::Ask),
        baseline_id: Set(None),
        created_at: Set(now),
        submitted_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建轮次");

    for (i, key) in keys.iter().enumerate() {
        ItemActive {
            id: Set(next_id()),
            round_id: Set(round_id),
            project_id: Set(project_id),
            question_key: Set(key.to_string()),
            sort_order: Set(i as i32),
            question: Set(format!("问题 {key}")),
            options: Set(Some(json!(["甲", "乙"]))),
            multi_select: Set(false),
            answer: Set(None),
            answer_text: Set(None),
            status: Set(ItemStatus::Unanswered),
            display_question: Set(None),
            display_options: Set(None),
            display_answer: Set(None),
            answer_source: Set(None),
            created_at: Set(now),
            answered_at: Set(None),
        }
        .insert(db)
        .await
        .expect("建题目");
    }
    (project_id, round_id)
}

async fn item_status(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    key: &str,
) -> (ItemStatus, Option<String>, Option<String>) {
    let item = ItemEntity::find()
        .filter(ItemColumn::ProjectId.eq(project_id))
        .filter(ItemColumn::QuestionKey.eq(key))
        .one(db)
        .await
        .expect("查题目")
        .expect("题目存在");
    (item.status, item.answer.clone(), item.answer_source.clone())
}

/// 部分闭合：闭合一条后轮次仍 collecting，其余条目保持 unanswered
#[tokio::test]
async fn partial_closure_keeps_round_collecting() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1", "q2"]).await;
    let outcome = close_items(
        &db,
        project_id,
        round_id,
        &[ItemClosure {
            question_key: "q1".to_string(),
            answer: Some("私有化部署".to_string()),
            skip: false,
            source: AnswerSource::User,
            display_answer: Some("装在自己服务器上".to_string()),
            note: Some("附言".to_string()),
        }],
    )
    .await
    .expect("闭合成功");
    assert_eq!(outcome.closed_count, 1);
    assert!(!outcome.round_closed, "仍有未闭合条目，轮次不得收口");

    let (status, answer, source) = item_status(&db, project_id, "q1").await;
    assert_eq!(status, ItemStatus::Answered);
    assert_eq!(answer.as_deref(), Some("私有化部署"));
    assert_eq!(source.as_deref(), Some("user"), "来源标记 user");
    let q2 = ItemEntity::find()
        .filter(ItemColumn::ProjectId.eq(project_id))
        .filter(ItemColumn::QuestionKey.eq("q2"))
        .one(&*db)
        .await
        .expect("查题目")
        .expect("题目存在");
    assert_eq!(
        q2.status,
        ItemStatus::Unanswered,
        "未提交条目保持 unanswered"
    );
    // 附言落在闭合条目的 answer_text
    let q1 = ItemEntity::find()
        .filter(ItemColumn::ProjectId.eq(project_id))
        .filter(ItemColumn::QuestionKey.eq("q1"))
        .one(&*db)
        .await
        .expect("查题目")
        .expect("题目存在");
    assert_eq!(q1.answer_text.as_deref(), Some("附言"));
}

/// 全终态自动收口：两条分两次闭合，第二次闭合后 round=submitted
#[tokio::test]
async fn full_closure_auto_submits_round() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1", "q2"]).await;
    let first = close_items(
        &db,
        project_id,
        round_id,
        &[ItemClosure {
            question_key: "q1".to_string(),
            answer: Some("甲".to_string()),
            skip: false,
            source: AnswerSource::User,
            display_answer: None,
            note: None,
        }],
    )
    .await
    .expect("首条闭合");
    assert!(!first.round_closed);

    let second = close_items(
        &db,
        project_id,
        round_id,
        &[ItemClosure {
            question_key: "q2".to_string(),
            answer: Some("乙".to_string()),
            skip: false,
            source: AnswerSource::User,
            display_answer: None,
            note: None,
        }],
    )
    .await
    .expect("次条闭合");
    assert!(second.round_closed, "全部条目终态 → 轮次自动收口");
    let round = RoundEntity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查轮次")
        .expect("轮次存在");
    assert_eq!(round.status, RoundStatus::Submitted);
    assert!(round.submitted_at.is_some());
    // 回读快照与 DB 一致，进度口径 = answered + skipped
    let (answered, total) = round_progress_of(&second.items);
    assert_eq!((answered, total), (2, 2));
}

/// 终态拒绝：已闭合条目再次提交 → Err(TerminalItems) 且不覆盖原答案
#[tokio::test]
async fn terminal_item_rejects_reclosure() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1", "q2"]).await;
    close_items(
        &db,
        project_id,
        round_id,
        &[ItemClosure {
            question_key: "q1".to_string(),
            answer: Some("原始答案".to_string()),
            skip: false,
            source: AnswerSource::User,
            display_answer: None,
            note: None,
        }],
    )
    .await
    .expect("首条闭合");

    let err = close_items(
        &db,
        project_id,
        round_id,
        &[ItemClosure {
            question_key: "q1".to_string(),
            answer: Some("篡改答案".to_string()),
            skip: false,
            source: AnswerSource::User,
            display_answer: None,
            note: None,
        }],
    )
    .await
    .expect_err("终态条目必须拒绝");
    assert!(
        matches!(err, CloseItemsError::TerminalItems { .. }),
        "实际: {err:?}"
    );
    assert_eq!(err.terminal_keys(), Some(["q1".to_string()].as_slice()));

    let (_, answer, _) = item_status(&db, project_id, "q1").await;
    assert_eq!(
        answer.as_deref(),
        Some("原始答案"),
        "一次闭合永久生效，禁止覆盖"
    );
}

/// skip 语义：skip 条目落 skipped、answer=None、来源强制 user
#[tokio::test]
async fn skip_item_marks_skipped_with_user_source() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1"]).await;
    let outcome = close_items(
        &db,
        project_id,
        round_id,
        &[ItemClosure {
            question_key: "q1".to_string(),
            answer: None,
            skip: true,
            source: AnswerSource::User,
            display_answer: None,
            note: None,
        }],
    )
    .await
    .expect("闭合成功");
    assert!(outcome.round_closed, "单题轮 skip 即全终态 → 自动收口");
    let (status, answer, source) = item_status(&db, project_id, "q1").await;
    assert_eq!(status, ItemStatus::Skipped);
    assert_eq!(answer, None);
    assert_eq!(source.as_deref(), Some("user"));
}

/// 来源标记 meeting：close_items 正确落 answer_source（代答工具路径）
#[tokio::test]
async fn meeting_source_marked_on_item() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1"]).await;
    close_items(
        &db,
        project_id,
        round_id,
        &[ItemClosure {
            question_key: "q1".to_string(),
            answer: Some("会议中已确认用 PG".to_string()),
            skip: false,
            source: AnswerSource::Meeting,
            display_answer: None,
            note: None,
        }],
    )
    .await
    .expect("闭合成功");
    let (status, answer, source) = item_status(&db, project_id, "q1").await;
    assert_eq!(status, ItemStatus::Answered);
    assert_eq!(answer.as_deref(), Some("会议中已确认用 PG"));
    assert_eq!(source.as_deref(), Some("meeting"));
    // Meeting 来源未传 display_answer → 回退 answer 本身
    let item = ItemEntity::find()
        .filter(ItemColumn::ProjectId.eq(project_id))
        .filter(ItemColumn::QuestionKey.eq("q1"))
        .one(&*db)
        .await
        .expect("查题目")
        .expect("题目存在");
    assert_eq!(item.display_answer.as_deref(), Some("会议中已确认用 PG"));
}

/// Meeting 来源不给答案（skip）→ Err(MeetingAnswerMissing)
#[tokio::test]
async fn meeting_source_requires_answer() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1"]).await;
    let err = close_items(
        &db,
        project_id,
        round_id,
        &[ItemClosure {
            question_key: "q1".to_string(),
            answer: None,
            skip: true,
            source: AnswerSource::Meeting,
            display_answer: None,
            note: None,
        }],
    )
    .await
    .expect_err("代答不允许 skip");
    assert!(matches!(err, CloseItemsError::MeetingAnswerMissing { .. }));
}

/// 非本项目的轮次 → Err(RoundNotFound)
#[tokio::test]
async fn round_of_other_project_rejected() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1"]).await;
    let other = next_id();
    let err = close_items(
        &db,
        other,
        round_id,
        &[ItemClosure {
            question_key: "q1".to_string(),
            answer: Some("甲".to_string()),
            skip: false,
            source: AnswerSource::User,
            display_answer: None,
            note: None,
        }],
    )
    .await
    .expect_err("跨项目轮次必须拒绝");
    assert!(matches!(err, CloseItemsError::RoundNotFound(_)));
    // 原项目条目未被动过
    let (status, _, _) = item_status(&db, project_id, "q1").await;
    assert_eq!(status, ItemStatus::Unanswered);
}

/// 未知 question_key → Err(UnknownKeys)（与 RoundNotFound 区分，不给模型误导文案）
#[tokio::test]
async fn unknown_key_rejected_with_unknown_keys_error() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1"]).await;
    let err = close_items(
        &db,
        project_id,
        round_id,
        &[ItemClosure {
            question_key: "不存在的key".to_string(),
            answer: Some("甲".to_string()),
            skip: false,
            source: AnswerSource::User,
            display_answer: None,
            note: None,
        }],
    )
    .await
    .expect_err("未知 key 必须拒绝");
    assert!(
        matches!(err, CloseItemsError::UnknownKeys { .. }),
        "实际: {err:?}"
    );
    // 存在条目未被动过
    let (status, _, _) = item_status(&db, project_id, "q1").await;
    assert_eq!(status, ItemStatus::Unanswered);
}
