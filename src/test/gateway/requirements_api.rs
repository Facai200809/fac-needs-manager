//! requirements_api：需求看板列表 / 详情 / 用户动作端点（confirm/rollback/retire）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::gateway::api::requirements

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::baseline_domain;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::models::questionnaire_item::{ActiveModel as ItemActive, ItemStatus};
use crate::shared::models::questionnaire_round::{ActiveModel as RoundActive, RoundStatus};
use crate::shared::models::requirement::{
    ActiveModel as ReqActive, Entity as ReqEntity, RequirementStatus,
};
use crate::shared::models::requirement_source::{ActiveModel as SrcActive, SourceKind};
use crate::shared::queue::JobQueue;
use crate::test::common::{MockQueue, connect_test_db, seed_all_artifacts};

fn app(db: sea_orm::DatabaseConnection) -> Router {
    build_router(AppState {
        db,
        queue: Arc::new(MockQueue::new()) as Arc<dyn JobQueue>,
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-req-{}", std::process::id())),
        ),
    })
}

async fn get(router: &Router, uri: String) -> (StatusCode, Value) {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

async fn post(router: &Router, uri: String, body: Option<Value>) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json");
    let req = match body {
        Some(v) => builder.body(Body::from(v.to_string())).expect("请求"),
        None => {
            builder = builder.header("content-length", "0");
            builder.body(Body::empty()).expect("请求")
        }
    };
    let resp = router.clone().oneshot(req).await.expect("响应");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, parsed)
}

/// 预置项目 + open 基线 + 需求（挂基线）+ 追溯链 + 澄清
async fn seed(db: &sea_orm::DatabaseConnection, status: RequirementStatus) -> (i64, i64, i64) {
    let now = now_millis();
    let project_id = next_id();
    ProjActive {
        id: Set(project_id),
        name: Set("需求看板测试".to_string()),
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
    let baseline_id = baseline_domain::ensure_initial_baseline(db, project_id)
        .await
        .expect("建基线 #1")
        .id;

    let req_id = next_id();
    ReqActive {
        id: Set(req_id),
        project_id: Set(project_id),
        title: Set("库存盘点".to_string()),
        story: Set("作为仓库管理员，想要盘点库存，以便月底对账".to_string()),
        acceptance_criteria: Set(
            json!([{ "given": "有库存", "when": "盘点", "then": "生成报告" }]),
        ),
        status: Set(status),
        version: Set(1),
        baseline_id: Set(baseline_id),
        origin_id: Set(req_id),
        deleted_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("建需求");

    SrcActive {
        id: Set(next_id()),
        requirement_id: Set(req_id),
        kind: Set(SourceKind::Message),
        ref_id: Set(project_id),
        quote: Set(Some("我想要能盘点的功能".to_string())),
        created_at: Set(now),
    }
    .insert(db)
    .await
    .expect("建追溯");

    // 澄清段数据源为问卷表聚合（ADR-009 Q1）：预置已提交轮次 + 题目
    let round_id = next_id();
    RoundActive {
        id: Set(round_id),
        project_id: Set(project_id),
        run_id: Set(next_id()),
        batch: Set(1),
        turn: Set(Some(1)),
        summary: Set(None),
        status: Set(RoundStatus::Submitted),
        tool_use_ids: Set(json!(["call-1"])),
        purpose: Set(crate::shared::models::questionnaire_round::RoundPurpose::Ask),
        baseline_id: Set(None),
        created_at: Set(now),
        submitted_at: Set(Some(now)),
    }
    .insert(db)
    .await
    .expect("建问卷轮次");
    ItemActive {
        id: Set(next_id()),
        round_id: Set(round_id),
        project_id: Set(project_id),
        question_key: Set("q1".to_string()),
        sort_order: Set(0),
        question: Set("盘点频率？".to_string()),
        options: Set(Some(json!(["每日", "每月"]))),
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
    .expect("建问卷题目");

    (project_id, req_id, baseline_id)
}

#[tokio::test]
async fn requirement_list_and_detail_with_sources() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, req_id, baseline_id) = seed(&db, RequirementStatus::Drafted).await;
    let router = app(db.clone());

    // 看板列表：含 baselineId/originId（camelCase 注入）
    let (status, list) = get(&router, format!("/api/projects/{project_id}/requirements")).await;
    assert_eq!(status, StatusCode::OK);
    let arr = list.as_array().expect("数组");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["title"], "库存盘点");
    assert_eq!(arr[0]["status"], "drafted");
    assert_eq!(
        arr[0]["baselineId"],
        json!(baseline_id),
        "DTO 注入 baselineId"
    );
    assert_eq!(arr[0]["originId"], json!(req_id), "DTO 注入 originId");

    // 详情：含 sources / clarifications
    let (status, detail) = get(
        &router,
        format!("/api/projects/{project_id}/requirements/{req_id}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["sources"].as_array().expect("sources").len(), 1);
    assert_eq!(
        detail["sources"][0]["quote"], "我想要能盘点的功能",
        "客户原话应留痕"
    );
    assert_eq!(
        detail["clarifications"]
            .as_array()
            .expect("clarifications")
            .len(),
        1
    );
    assert_eq!(detail["clarifications"][0]["question"], "盘点频率？");
    assert_eq!(detail["clarifications"][0]["status"], "open");

    // 不存在 → 404
    let (status, _) = get(
        &router,
        format!("/api/projects/{project_id}/requirements/999999"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// 动作端点全链：confirm 200（幂等）→ rollback 200 version+1 → retire 空/非空 rationale
#[tokio::test]
async fn user_action_endpoints_full_flow() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, req_id, _baseline_id) = seed(&db, RequirementStatus::Drafted).await;
    let router = app(db.clone());
    let base = format!("/api/projects/{project_id}/requirements/{req_id}");

    // confirm → 200 confirmed；重复 confirm 幂等 200
    let (status, body) = post(&router, format!("{base}/confirm"), None).await;
    assert_eq!(status, StatusCode::OK, "confirm 应 200：{body}");
    assert_eq!(body["status"], "confirmed");
    let (status, body) = post(&router, format!("{base}/confirm"), None).await;
    assert_eq!(status, StatusCode::OK, "重复 confirm 幂等 200：{body}");

    // rollback → 200 drafted version+1
    let (status, body) = post(&router, format!("{base}/rollback"), None).await;
    assert_eq!(status, StatusCode::OK, "rollback 应 200：{body}");
    assert_eq!(body["status"], "drafted");
    assert_eq!(body["version"], json!(2), "回退重开版本 +1");

    // drafted 回退 → 409 not_confirmed
    let (status, body) = post(&router, format!("{base}/rollback"), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "drafted 回退应 409：{body}");
    assert_eq!(body["reason"], "not_confirmed");

    // retire 空 rationale → 400 rationale_required
    let (status, body) = post(
        &router,
        format!("{base}/retire"),
        Some(json!({"rationale": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "空理由应 400：{body}");
    assert_eq!(body["reason"], "rationale_required");

    // retire 带 rationale → 200；view=retired 可见，active 消失
    let (status, body) = post(
        &router,
        format!("{base}/retire"),
        Some(json!({"rationale": "客户不要了"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "retire 应 200：{body}");
    assert!(body["status"] == "confirmed" || body["status"] == "drafted");

    let (_, active) = get(&router, format!("/api/projects/{project_id}/requirements")).await;
    assert_eq!(
        active.as_array().expect("数组").len(),
        0,
        "已废弃条目不在 active"
    );

    let (_, retired) = get(
        &router,
        format!("/api/projects/{project_id}/requirements?view=retired"),
    )
    .await;
    let arr = retired.as_array().expect("数组");
    assert_eq!(arr.len(), 1, "已废弃筛选可见");
    assert_eq!(arr[0]["id"], json!(req_id));

    // 已删条目详情 → 404
    let (status, _) = get(&router, base).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "已删条目详情应 404");
}

/// 无 open 基线（已 seal 未开新周期）→ 动作端点 409 no_open_baseline
#[tokio::test]
async fn actions_without_open_baseline_conflict() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, req_id, baseline_id) = seed(&db, RequirementStatus::Confirmed).await;
    seed_all_artifacts(&db, project_id).await;
    crate::test::common::seed_all_closed_audit(&db, project_id, baseline_id).await;
    baseline_domain::seal_baseline(&db, project_id, baseline_id)
        .await
        .expect("定稿（无 open 基线态）");
    let router = app(db.clone());
    let base = format!("/api/projects/{project_id}/requirements/{req_id}");

    for action in ["confirm", "rollback"] {
        let (status, body) = post(&router, format!("{base}/{action}"), None).await;
        assert_eq!(
            status,
            StatusCode::CONFLICT,
            "{action} 无 open 基线应 409：{body}"
        );
        assert_eq!(body["reason"], "no_open_baseline");
    }
    let (status, body) = post(
        &router,
        format!("{base}/retire"),
        Some(json!({"rationale": "x"})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "retire 无 open 基线应 409：{body}"
    );
    assert_eq!(body["reason"], "no_open_baseline");
}

/// retire 软删条目在看板不可见（列表过滤已删 + 详情 404，复用领域服务口径）
#[tokio::test]
async fn retired_requirement_hidden_from_dashboard() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, req_id, _) = seed(&db, RequirementStatus::Drafted).await;

    // 软删 seeded 条目（等价 retire 语义）
    let row = ReqEntity::find_by_id(req_id)
        .one(&*db)
        .await
        .expect("查条目")
        .expect("存在");
    crate::shared::models::requirement::ActiveModel {
        id: Set(row.id),
        deleted_at: Set(Some(now_millis())),
        ..Default::default()
    }
    .update(&*db)
    .await
    .expect("软删");

    let router = app(db.clone());

    // 列表：已删条目不出现
    let (status, list) = get(&router, format!("/api/projects/{project_id}/requirements")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().expect("数组").len(), 0, "已删条目不出现");

    // 详情：已删 → 404
    let (status, _) = get(
        &router,
        format!("/api/projects/{project_id}/requirements/{req_id}"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "已删条目详情应 404");
}
