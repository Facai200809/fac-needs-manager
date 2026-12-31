//! questionnaire_partial_submit：条目级提交语义（ADR-017）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: src::gateway::api::questionnaire::submit_answers（条目级改造后）

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::models::agent_run::ActiveModel as RunActive;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::chat_message::{Column as MsgColumn, Entity as MsgEntity};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::models::questionnaire_item::{
    ActiveModel as ItemActive, Column as ItemColumn, Entity as ItemEntity, ItemStatus,
};
use crate::shared::models::questionnaire_round::{
    ActiveModel as RoundActive, Entity as RoundEntity, RoundStatus,
};
use crate::test::common::{MockQueue, connect_test_db};

fn app(db: sea_orm::DatabaseConnection, queue: Arc<MockQueue>) -> Router {
    build_router(AppState {
        db,
        queue,
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-q-partial-{}", std::process::id())),
        ),
    })
}

/// 预置：项目 + collecting 轮（tool_use_ids 可配）+ N 道题
async fn seed_round(
    db: &sea_orm::DatabaseConnection,
    keys: &[&str],
    tool_use_ids: serde_json::Value,
) -> (i64, i64) {
    let now = now_millis();
    let project_id = next_id();
    ProjActive {
        id: Set(project_id),
        name: Set("条目级提交测试".to_string()),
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
        tool_use_ids: Set(tool_use_ids),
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
            options: Set(None),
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

async fn submit(
    router: &Router,
    project_id: i64,
    round_id: i64,
    answers: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/projects/{project_id}/questionnaires/{round_id}/submit"
                ))
                .header("content-type", "application/json")
                .body(Body::from(json!({ "answers": answers }).to_string()))
                .expect("请求"),
        )
        .await
        .expect("响应");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("体");
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or(json!(null));
    (status, body)
}

/// 部分提交：202 + roundClosed=false，不入队不动 run，轮次保持 collecting
#[tokio::test]
async fn partial_submit_does_not_link_run() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = Arc::new(MockQueue::new());
    let (project_id, round_id) = seed_round(&db, &["q1", "q2"], json!(["call-x"])).await;
    let router = app(db.clone(), queue.clone());

    let (status, ack) = submit(
        &router,
        project_id,
        round_id,
        json!([{"questionKey": "q1", "answer": "甲"}]),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(ack["roundClosed"], false, "未全终态不联动");
    assert_eq!(ack["jobId"], 0);
    assert_eq!(ack["jobKind"], "none");
    assert!(queue.claim_all_for_test().is_empty(), "未联动不入队");

    let round = RoundEntity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查轮次")
        .expect("轮次存在");
    assert_eq!(round.status, RoundStatus::Collecting, "轮次保持收集态");
    let item = ItemEntity::find()
        .filter(ItemColumn::ProjectId.eq(project_id))
        .filter(ItemColumn::QuestionKey.eq("q1"))
        .one(&*db)
        .await
        .expect("查题")
        .expect("题存在");
    assert_eq!(item.status, ItemStatus::Answered);
    assert_eq!(item.answer_source.as_deref(), Some("user"), "来源标记 user");
}

/// 缺失条目不再报错（条目级语义核心）；多余 key 仍 400；已终态条目 400
#[tokio::test]
async fn validation_chain_item_level_semantics() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(&db, &["q1", "q2"], json!(["call-x"])).await;
    let router = app(db.clone(), Arc::new(MockQueue::new()));

    // 多余 key → 400
    let (status, _) = submit(
        &router,
        project_id,
        round_id,
        json!([{"questionKey": "q1", "answer": "甲"}, {"questionKey": "zzz", "answer": "乙"}]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "多余 key 仍拒绝");

    // 缺失不报错（条目级语义核心）：先提交 q1 → 部分提交合法，未收口
    let (status, ack) = submit(
        &router,
        project_id,
        round_id,
        json!([{"questionKey": "q1", "answer": "甲"}]),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(ack["roundClosed"], false);

    // 再提交 q2 → 全终态 → 收口联动（延续 run Start）
    let (status, ack) = submit(
        &router,
        project_id,
        round_id,
        json!([{"questionKey": "q2", "answer": "乙"}]),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(ack["roundClosed"], true, "两次部分提交后全终态 → 收口联动");
    assert_eq!(ack["jobKind"], "start", "无 run → 延续 run Start");

    // 收口后再提交 → 409（轮次状态闸门先于条目检查：round 已 submitted；
    // 错误响应为纯文本，body 非 JSON → 断言状态码即可）
    let (status, _) = submit(
        &router,
        project_id,
        round_id,
        json!([{"questionKey": "q1", "answer": "篡改"}]),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

/// 整卷一次提交（前端旧调用形态 = 一次提交全部条目）→ 联动 + 对话投影落库
#[tokio::test]
async fn full_round_submit_projects_user_message_and_starts() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = Arc::new(MockQueue::new());
    let (project_id, round_id) = seed_round(&db, &["q1", "q2"], json!(["call-x"])).await;
    let router = app(db.clone(), queue.clone());

    let (status, ack) = submit(
        &router,
        project_id,
        round_id,
        json!([
            {"questionKey": "q1", "answer": "甲"},
            {"questionKey": "q2", "answer": "乙"}
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(ack["roundClosed"], true);
    assert_eq!(ack["jobKind"], "start");

    // 入队 Start，payload 含投影内容与 batch
    let jobs = queue.claim_all_for_test();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].1, "start");
    assert!(
        jobs[0].2["content"]
            .as_str()
            .unwrap_or("")
            .contains("问卷提交"),
        "投影文本"
    );
    assert!(jobs[0].2["content"].as_str().unwrap_or("").contains("甲"));

    // 对话投影消息落库（真源是对话消息表）
    let msgs = MsgEntity::find()
        .filter(MsgColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查消息");
    assert_eq!(msgs.len(), 1, "延续 run 用户输入落库");
    assert!(msgs[0].run_id.is_none(), "run_id 由 worker 创建 run 后回填");
}

/// waiting run + 挂起集匹配 → decisions Resume 注入（双桥梁另一端）
#[tokio::test]
async fn waiting_run_with_matching_suspension_resumes() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = Arc::new(MockQueue::new());
    let (project_id, round_id) = seed_round(&db, &["q1", "q2"], json!(["call-x"])).await;
    // waiting run，挂起调用含 call-x（与轮次 tool_use_ids 匹配）
    let now = now_millis();
    RunActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        status: Set("waiting".to_string()),
        batch: Set(1),
        turn: Set(1),
        total_turns: Set(0),
        cost_cny: Set(0.0),
        state: Set(Some(json!({
            "suspendedCalls": [
                {"toolUseId": "call-x", "args": {"questions": [
                    {"question_id": "q1", "text": "问题 q1"},
                    {"question_id": "q2", "text": "问题 q2"}
                ]}}
            ]
        }))),
        summary: Set(None),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("建 run");
    let router = app(db.clone(), queue.clone());

    let (status, ack) = submit(
        &router,
        project_id,
        round_id,
        json!([
            {"questionKey": "q1", "answer": "甲"},
            {"questionKey": "q2", "answer": "乙"}
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(ack["roundClosed"], true);
    assert_eq!(ack["jobKind"], "resume", "挂起集匹配 → Resume 注入");

    let jobs = queue.claim_all_for_test();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].1, "resume");
    assert!(jobs[0].2["decisions"].is_array(), "decisions 注入");
}
