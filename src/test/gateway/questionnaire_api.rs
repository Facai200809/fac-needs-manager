//! questionnaire_api：submit 校验链 / 事务 / G6 fail-fast / 入队失败补偿 / 消息表零写入
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::gateway::api::questionnaire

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
    ActiveModel as RoundActive, Entity as RoundEntity, RoundPurpose, RoundStatus,
};
use crate::shared::queue::{JobQueue, NewJob};
use crate::test::common::{MockQueue, connect_test_db};

fn app(db: sea_orm::DatabaseConnection, queue: Arc<dyn JobQueue>) -> Router {
    build_router(AppState {
        db,
        queue,
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-q-api-{}", std::process::id())),
        ),
    })
}

/// 入队恒失败的队列（补偿回退路径模拟）
struct FailingQueue;

#[async_trait::async_trait]
impl JobQueue for FailingQueue {
    async fn enqueue(
        &self,
        _job: NewJob,
    ) -> anyhow::Result<crate::shared::models::agent_run_job::Model> {
        Err(anyhow::anyhow!("模拟队列不可用"))
    }
    async fn claim(&self) -> anyhow::Result<Option<crate::shared::models::agent_run_job::Model>> {
        Ok(None)
    }
    async fn complete(&self, _job_id: i64, _claimed_at: Option<i64>) -> anyhow::Result<()> {
        Ok(())
    }
    async fn fail(
        &self,
        _job_id: i64,
        _claimed_at: Option<i64>,
        _reason: &str,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    async fn reclaim_stale(&self, _older_than_ms: i64) -> anyhow::Result<u64> {
        Ok(0)
    }
}

/// 预置：项目 + waiting run（call-a 一题 q1，call-b 一题 q2）+ collecting 轮（2 题）
async fn seed(db: &sea_orm::DatabaseConnection) -> (i64, i64) {
    let now = now_millis();
    let project_id = next_id();
    ProjActive {
        id: Set(project_id),
        name: Set("问卷提交测试".to_string()),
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

    let run_id = next_id();
    RunActive {
        id: Set(run_id),
        project_id: Set(project_id),
        status: Set("waiting".to_string()),
        batch: Set(2),
        turn: Set(1),
        total_turns: Set(24),
        cost_cny: Set(0.01),
        state: Set(Some(json!({"suspendedCalls": [
            {"toolUseId": "call-a", "toolName": "ask_user", "args": {"questions": [
                {"question_id": "q1", "text": "部署环境？", "options": ["政务云", "自建"]}]}},
            {"toolUseId": "call-b", "toolName": "ask_user", "args": {"questions": [
                {"question_id": "q2", "text": "预算范围？"}]}}
        ]}))),
        summary: Set(None),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("建 waiting run");

    let round_id = next_id();
    RoundActive {
        id: Set(round_id),
        project_id: Set(project_id),
        run_id: Set(run_id),
        batch: Set(2),
        turn: Set(Some(1)),
        summary: Set(None),
        status: Set(RoundStatus::Collecting),
        tool_use_ids: Set(json!(["call-a", "call-b"])),
        purpose: Set(RoundPurpose::Ask),
        baseline_id: Set(None),
        created_at: Set(now),
        submitted_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建问卷轮");

    for (key, text, opts) in [
        ("q1", "部署环境？", json!(["政务云", "自建"])),
        ("q2", "预算范围？", serde_json::Value::Null),
    ] {
        ItemActive {
            id: Set(next_id()),
            round_id: Set(round_id),
            project_id: Set(project_id),
            question_key: Set(key.to_string()),
            sort_order: Set(0),
            question: Set(text.to_string()),
            options: Set(if opts.is_null() { None } else { Some(opts) }),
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
    body: serde_json::Value,
) -> (StatusCode, String) {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/projects/{project_id}/questionnaires/{round_id}/submit"
                ))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("请求"),
        )
        .await
        .expect("响应");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("响应体");
    // 成功体是 JSON，错误体是纯文本——统一回字符串断言
    (status, String::from_utf8_lossy(&bytes).to_string())
}

/// 答满提交：202 + items 落答案 + round=submitted + Resume 入队 + 消息表零写入（G4）
#[tokio::test]
async fn full_submission_writes_questionnaire_and_enqueues_resume() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed(&db).await;
    let queue = Arc::new(MockQueue::new());
    let router = app(db.clone(), queue.clone());

    let (status, ack) = submit(
        &router,
        project_id,
        round_id,
        json!({
            "answers": [
                {"questionKey": "q1", "answer": "政务云"},
                {"questionKey": "q2", "answer": "50 万内"}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "答满提交应 202：{ack}");
    assert!(
        ack.contains("\"roundId\"") && ack.contains(&round_id.to_string()),
        "ack：{ack}"
    );
    assert!(ack.contains("resume"), "jobKind=resume：{ack}");

    // 问卷真源：items 落答案、round=submitted
    let items = ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(round_id))
        .all(&*db)
        .await
        .expect("查询题目");
    assert!(items.iter().all(|i| i.status == ItemStatus::Answered));
    assert!(items.iter().all(|i| i.answered_at.is_some()));
    let round = RoundEntity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查询轮次")
        .expect("轮次存在");
    assert_eq!(round.status, RoundStatus::Submitted);
    assert!(round.submitted_at.is_some());

    // Resume 入队：decisions 覆盖全部挂起调用
    let jobs = queue.claim_all_for_test();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].1, "resume");
    let decisions = jobs[0].2["decisions"].as_array().expect("decisions");
    assert_eq!(decisions.len(), 2, "每个挂起调用一条 decision");
    let value = decisions[0]["value"].as_str().expect("value JSON 文本");
    assert!(value.contains("q1"), "答案 JSON 含 questionId：{value}");

    // G4：消息表零写入（答卷不走 chat）
    let msgs = MsgEntity::find()
        .filter(MsgColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查询消息");
    assert!(msgs.is_empty(), "答卷路径消息表零新行");
}

/// 条目级提交语义（ADR-017）：缺题不再报错（部分提交 202）；多余 key → 400；
/// 非 skip 空白答案 → 400
#[tokio::test]
async fn partial_submission_rejected_with_missing_keys() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed(&db).await;
    let router = app(db.clone(), Arc::new(MockQueue::new()));

    // 缺 q2：条目级语义下合法（202，未收口，不入队）
    let (status, ack) = submit(
        &router,
        project_id,
        round_id,
        json!({ "answers": [{"questionKey": "q1", "answer": "政务云"}] }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert!(ack.contains("\"roundClosed\":false"), "缺题不收口：{ack}");
    assert!(ack.contains("\"jobKind\":\"none\""), "未收口不联动：{ack}");

    // 多余 key
    let (status, body) = submit(
        &router,
        project_id,
        round_id,
        json!({
            "answers": [
                {"questionKey": "q1", "answer": "政务云"},
                {"questionKey": "q2", "answer": "50 万"},
                {"questionKey": "q9", "answer": "多余"}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("q9"), "多余 key 清单：{body}");

    // 非 skip 空白答案
    let (status, _) = submit(
        &router,
        project_id,
        round_id,
        json!({
            "answers": [
                {"questionKey": "q1", "answer": "   "},
                {"questionKey": "q2", "answer": "50 万"}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "非 skip 空白答案应 400");

    // 答案不落库（校验失败短路）
    let round = RoundEntity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查询")
        .expect("存在");
    assert_eq!(round.status, RoundStatus::Collecting, "校验失败不落库");
}

/// skip 提交：skip 题落 status=skipped（Q4），仍可通过完整校验
#[tokio::test]
async fn skip_submission_marks_items_skipped() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed(&db).await;
    let queue = Arc::new(MockQueue::new());
    let router = app(db.clone(), queue.clone());

    let (status, _) = submit(
        &router,
        project_id,
        round_id,
        json!({
            "answers": [
                {"questionKey": "q1", "answer": "政务云"},
                {"questionKey": "q2", "answer": "", "skip": true}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "skip 视为完成，答满可提交");

    let items = ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(round_id))
        .all(&*db)
        .await
        .expect("查询题目");
    let q2 = items.iter().find(|i| i.question_key == "q2").expect("q2");
    assert_eq!(q2.status, ItemStatus::Skipped);
    assert!(q2.answer.is_none(), "skip 时 answer 为空");
    let decisions = queue.claim_all_for_test()[0].2["decisions"].clone();
    assert!(
        decisions.to_string().contains("（用户跳过）"),
        "skip 题注入跳过语义：{decisions}"
    );
}

/// 状态门禁：轮次已提交 → 409；run 不在 waiting → 409（答案不落）
#[tokio::test]
async fn submission_on_closed_round_or_run_conflicts() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed(&db).await;
    let queue = Arc::new(MockQueue::new());
    let router = app(db.clone(), queue.clone());

    // 首次提交成功
    let (status, _) = submit(
        &router,
        project_id,
        round_id,
        json!({
            "answers": [
                {"questionKey": "q1", "answer": "政务云"},
                {"questionKey": "q2", "answer": "50 万"}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    // 重复提交 → 409
    let (status, body) = submit(
        &router,
        project_id,
        round_id,
        json!({
            "answers": [
                {"questionKey": "q1", "answer": "政务云"},
                {"questionKey": "q2", "answer": "50 万"}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "重复提交 409：{body}");

    // run 已收口 → 不再 409（ADR-010 启停联动）：轮次挂起调用 ⊆ suspendedCalls
    // 的判定失败 → 走延续 run Start（问卷结论投影为用户输入），答卷照常受理
    let run = crate::shared::models::agent_run::Entity::find()
        .filter(crate::shared::models::agent_run::Column::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 存在");
    crate::shared::models::agent_run::ActiveModel {
        id: Set(run.id),
        status: Set("completed".to_string()),
        ..Default::default()
    }
    .update(&*db)
    .await
    .expect("收口 run");
    // 重建一个 collecting 轮（模拟另一轮未提交但 run 已收口），带完整题目
    let now = now_millis();
    let round2 = next_id();
    RoundActive {
        id: Set(round2),
        project_id: Set(project_id),
        run_id: Set(run.id),
        batch: Set(2),
        turn: Set(None),
        summary: Set(None),
        status: Set(RoundStatus::Collecting),
        tool_use_ids: Set(json!(["call-a"])),
        purpose: Set(RoundPurpose::Ask),
        baseline_id: Set(None),
        created_at: Set(now),
        submitted_at: Set(None),
    }
    .insert(&*db)
    .await
    .expect("建轮次");
    ItemActive {
        id: Set(next_id()),
        round_id: Set(round2),
        project_id: Set(project_id),
        question_key: Set("q1".to_string()),
        sort_order: Set(0),
        question: Set("部署环境？".to_string()),
        options: Set(Some(json!(["政务云", "自建"]))),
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
    .insert(&*db)
    .await
    .expect("建题目");
    let (status, _) = submit(
        &router,
        project_id,
        round2,
        json!({ "answers": [{"questionKey": "q1", "answer": "政务云"}] }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "run 已收口 → 延续 run Start 照常受理"
    );
    let jobs = queue.claim_all_for_test();
    assert_eq!(jobs.len(), 2, "round1 已 Resume 入队 + round2 延续 Start");
    assert_eq!(jobs[0].1, "resume");
    assert_eq!(jobs[1].1, "start", "延续 run Start 入队");
}

/// 入队失败补偿：round 回退 collecting，items 保留答案可重提交（ADR-009 G6 链路）
#[tokio::test]
async fn enqueue_failure_reverts_round_to_collecting() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed(&db).await;
    let router = app(db.clone(), Arc::new(FailingQueue));

    let (status, _) = submit(
        &router,
        project_id,
        round_id,
        json!({
            "answers": [
                {"questionKey": "q1", "answer": "政务云"},
                {"questionKey": "q2", "answer": "50 万"}
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "入队失败 500");

    let round = RoundEntity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查询轮次")
        .expect("轮次存在");
    assert_eq!(round.status, RoundStatus::Collecting, "补偿回退 collecting");
    let items = ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(round_id))
        .all(&*db)
        .await
        .expect("查询题目");
    assert!(
        items
            .iter()
            .all(|i| i.status == ItemStatus::Unanswered && i.answer.is_none()),
        "本批闭合条目回退 unanswered（条目级语义下可重新提交）"
    );
}

/// 404：轮次不存在 / 轮次不属于该项目；GET 详情与列表形状
#[tokio::test]
async fn questionnaire_query_endpoints_shape_and_404() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed(&db).await;
    let router = app(db.clone(), Arc::new(MockQueue::new()));

    // 列表：1 轮 + items + progress
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{project_id}/questionnaires"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("体");
    let list: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    let arr = list.as_array().expect("数组");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["status"], "collecting");
    assert_eq!(arr[0]["progress"]["total"], 2);
    assert_eq!(arr[0]["progress"]["answered"], 0);
    assert_eq!(arr[0]["items"].as_array().expect("items").len(), 2);

    // 详情
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/projects/{project_id}/questionnaires/{round_id}"
                ))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::OK);

    // 轮次不存在 → 404
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/projects/{project_id}/questionnaires/{}",
                    next_id()
                ))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // 轮次属于其他项目 → 404
    let other = next_id();
    let now = now_millis();
    ProjActive {
        id: Set(other),
        name: Set("其他项目".to_string()),
        description: Set(String::new()),
        created_at: Set(now),
        updated_at: Set(now),
        deleted_at: Set(None),
        mode: Set(crate::shared::interview_domain::MODE_QUESTIONNAIRE.to_string()),
        speaker_map: Set(None),
    }
    .insert(&*db)
    .await
    .expect("建项目");
    let resp = router
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{other}/questionnaires/{round_id}"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND, "轮次跨项目不可见");
}
