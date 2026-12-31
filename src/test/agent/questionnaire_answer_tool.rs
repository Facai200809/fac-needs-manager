//! questionnaire_answer_tool：问卷代答闭合工具（ADR-017 决策 3）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: src::agent::tools::questionnaire_answer::QuestionnaireAnswer

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::agent::tools::questionnaire_answer::QuestionnaireAnswer;
use crate::agent::tools::{Tool, ToolContext};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::models::questionnaire_item::{
    ActiveModel as ItemActive, Column as ItemColumn, Entity as ItemEntity, ItemStatus,
};
use crate::shared::models::questionnaire_round::{
    ActiveModel as RoundActive, Entity as RoundEntity, RoundStatus,
};
use crate::test::common::connect_test_db;

/// 预置：项目 + collecting 轮 + N 道题；返回 (project_id, round_id)
async fn seed_round(db: &sea_orm::DatabaseConnection, keys: &[&str]) -> (i64, i64) {
    let now = now_millis();
    let project_id = next_id();
    ProjActive {
        id: Set(project_id),
        name: Set("代答工具测试".to_string()),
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

/// 工具上下文（db 注入；run_id 供溯源日志）
fn ctx(db: &sea_orm::DatabaseConnection, project_id: i64) -> ToolContext {
    ToolContext {
        session_id: "sess".to_string(),
        project_id,
        workspace: std::env::temp_dir().join("fde-q-answer-tool"),
        batch: 1,
        turn: 1,
        db: Some(db.clone()),
        run_id: Some(next_id()),
        llm: None,
        prototype_build: None,
    }
}

async fn item_of(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    key: &str,
) -> crate::shared::models::questionnaire_item::Model {
    ItemEntity::find()
        .filter(ItemColumn::ProjectId.eq(project_id))
        .filter(ItemColumn::QuestionKey.eq(key))
        .one(db)
        .await
        .expect("查题目")
        .expect("题目存在")
}

/// 代答闭合：unanswered 条目闭合成功，来源标记 meeting，剩余条目计数正确
#[tokio::test]
async fn tool_closes_unanswered_items() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1", "q2"]).await;
    let result = QuestionnaireAnswer
        .call(
            json!({
                "roundId": round_id,
                "answers": [{"questionKey": "q1", "answer": "会议中确认用 PG 库"}]
            }),
            &ctx(&db, project_id),
        )
        .await;
    assert!(!result.is_error, "闭合成功不应报错: {}", result.content);
    assert!(
        result.content.contains("已闭合 1 条"),
        "实际: {}",
        result.content
    );
    assert!(
        result.content.contains("剩余 1 条"),
        "实际: {}",
        result.content
    );

    let item = item_of(&db, project_id, "q1").await;
    assert_eq!(item.status, ItemStatus::Answered);
    assert_eq!(
        item.answer_source.as_deref(),
        Some("meeting"),
        "来源必须可区分"
    );
    // 轮次仍 collecting（未全终态）
    let round = RoundEntity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查轮次")
        .expect("轮次存在");
    assert_eq!(round.status, RoundStatus::Collecting);
}

/// 全部条目闭合 → round 自动收口 submitted，结果文本提示"已全部闭合"
#[tokio::test]
async fn tool_closing_all_items_submits_round() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1", "q2"]).await;
    let result = QuestionnaireAnswer
        .call(
            json!({
                "roundId": round_id,
                "answers": [
                    {"questionKey": "q1", "answer": "答案一"},
                    {"questionKey": "q2", "answer": "答案二"}
                ]
            }),
            &ctx(&db, project_id),
        )
        .await;
    assert!(!result.is_error, "实际: {}", result.content);
    assert!(
        result.content.contains("已全部闭合"),
        "实际: {}",
        result.content
    );
    let round = RoundEntity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查轮次")
        .expect("轮次存在");
    assert_eq!(round.status, RoundStatus::Submitted);
}

/// 终态拒绝：已闭合条目再次代答 → is_error（模型可读，可换目标重调），原答案不覆盖。
/// 单题轮首次代答即全终态 → 轮次自动收口，二次调用应报"轮次不可提交"。
#[tokio::test]
async fn tool_rejects_terminal_items() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1"]).await;
    let first = QuestionnaireAnswer
        .call(
            json!({"roundId": round_id, "answers": [{"questionKey": "q1", "answer": "第一次"}]}),
            &ctx(&db, project_id),
        )
        .await;
    assert!(!first.is_error);
    let second = QuestionnaireAnswer
        .call(
            json!({"roundId": round_id, "answers": [{"questionKey": "q1", "answer": "篡改"}]}),
            &ctx(&db, project_id),
        )
        .await;
    assert!(second.is_error, "终态后必须拒绝: {}", second.content);
    assert!(
        second.content.contains("不可提交"),
        "单题轮全终态后轮次已收口: {}",
        second.content
    );
    let item = item_of(&db, project_id, "q1").await;
    assert_eq!(item.answer.as_deref(), Some("第一次"), "一次闭合永久生效");
}

/// 多题轮的条目级终态拒绝：闭合一条后，再次提交含该条的集合 → 报"已闭合"key 清单
#[tokio::test]
async fn tool_rejects_reclosure_in_multi_item_round() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1", "q2"]).await;
    let first = QuestionnaireAnswer
        .call(
            json!({"roundId": round_id, "answers": [{"questionKey": "q1", "answer": "第一次"}]}),
            &ctx(&db, project_id),
        )
        .await;
    assert!(!first.is_error);
    let second = QuestionnaireAnswer
        .call(
            json!({"roundId": round_id, "answers": [
                {"questionKey": "q1", "answer": "篡改"},
                {"questionKey": "q2", "answer": "补充"}
            ]}),
            &ctx(&db, project_id),
        )
        .await;
    assert!(
        second.is_error,
        "含终态条目必须整体拒绝: {}",
        second.content
    );
    assert!(
        second.content.contains("已闭合"),
        "错误文本附 key 清单: {}",
        second.content
    );
    // 整体拒绝：q2 也不得被闭合
    let q2 = item_of(&db, project_id, "q2").await;
    assert_eq!(q2.status, ItemStatus::Unanswered, "终态拒绝是整体性的");
}

/// 空答案代答 → is_error（代答必须给出答案）
#[tokio::test]
async fn tool_rejects_blank_answer() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1"]).await;
    let result = QuestionnaireAnswer
        .call(
            json!({"roundId": round_id, "answers": [{"questionKey": "q1", "answer": "  "}]}),
            &ctx(&db, project_id),
        )
        .await;
    assert!(result.is_error);
    let item = item_of(&db, project_id, "q1").await;
    assert_eq!(item.status, ItemStatus::Unanswered, "无效代答不得闭合条目");
}

/// 缺 roundId / 空 answers → is_error（参数面校验）
#[tokio::test]
async fn tool_validates_input_shape() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1"]).await;
    let missing_round = QuestionnaireAnswer
        .call(
            json!({"answers": [{"questionKey": "q1", "answer": "甲"}]}),
            &ctx(&db, project_id),
        )
        .await;
    assert!(missing_round.is_error);
    let empty_answers = QuestionnaireAnswer
        .call(
            json!({"roundId": round_id, "answers": []}),
            &ctx(&db, project_id),
        )
        .await;
    assert!(empty_answers.is_error);
    // 轮次未被误动
    let round = RoundEntity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查轮次")
        .expect("轮次存在");
    assert_eq!(round.status, RoundStatus::Collecting);
}
