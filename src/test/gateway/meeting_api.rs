//! meeting_api：移动端片段上行 + token 中间件（ADR-017 决策 1）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: src::gateway::api::meeting::ingest_transcript · src::gateway::auth

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set};
use serde_json::json;
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::meeting_fragment::{Column as FragmentColumn, Entity as FragmentEntity};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::test::common::{MockQueue, connect_test_db};

const TOKEN: &str = "test-mobile-token";

/// 路由（token 可配，覆盖 401/503 两条中间件路径）
fn app(db: sea_orm::DatabaseConnection, token: Option<&str>) -> Router {
    let base = crate::test::common::test_cfg(
        std::env::temp_dir().join(format!("fde-meeting-{}", std::process::id())),
    );
    let mut cfg = (*base).clone();
    cfg.gateway_api_token = token.map(str::to_string);
    build_router(AppState {
        db,
        queue: Arc::new(MockQueue::new()),
        cfg: Arc::new(cfg),
    })
}

/// 预置项目
async fn seed_project(db: &sea_orm::DatabaseConnection) -> i64 {
    let now = now_millis();
    let id = next_id();
    ProjActive {
        id: Set(id),
        name: Set("会议上行测试".to_string()),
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
    id
}

async fn post_transcript(
    router: &Router,
    project_id: i64,
    body: serde_json::Value,
) -> axum::response::Response {
    router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/mobile/projects/{project_id}/meeting/transcript"
                ))
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::from(body.to_string()))
                .expect("请求"),
        )
        .await
        .expect("响应")
}

/// 正常上行：202、片段落库、入队 Summarize、seq 从 1 递增
#[tokio::test]
async fn ingest_stores_fragment_and_enqueues_summarize() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = Arc::new(MockQueue::new());
    let project_id = seed_project(&db).await;
    let base = crate::test::common::test_cfg(
        std::env::temp_dir().join(format!("fde-meeting-ok-{}", std::process::id())),
    );
    let mut cfg = (*base).clone();
    cfg.gateway_api_token = Some(TOKEN.to_string());
    let router = build_router(AppState {
        db: db.clone(),
        queue: queue.clone(),
        cfg: Arc::new(cfg),
    });

    let resp = post_transcript(&router, project_id, json!({"content": "第一段转写"})).await;
    assert_eq!(resp.status(), StatusCode::ACCEPTED, "202 已受理");
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("体");
    let ack: serde_json::Value = serde_json::from_slice(&bytes).expect("ack JSON");
    assert_eq!(ack["seq"], 1);
    assert_eq!(ack["jobId"], 1, "MockQueue 自增 job id");
    let fragment_id = ack["fragmentId"].as_i64().expect("fragmentId");

    // 落库断言
    let frag = FragmentEntity::find_by_id(fragment_id)
        .one(&*db)
        .await
        .expect("查片段")
        .expect("片段存在");
    assert_eq!(frag.content, "第一段转写");
    assert_eq!(frag.summary, None, "待总结");

    // 入队断言：Summarize + payload fragmentId
    let jobs = queue.claim_all_for_test();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].1, "summarize");
    assert_eq!(jobs[0].2["fragmentId"], fragment_id);

    // 第二段：seq 递增
    let resp = post_transcript(&router, project_id, json!({"content": "第二段转写"})).await;
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("体");
    let ack2: serde_json::Value = serde_json::from_slice(&bytes).expect("ack JSON");
    assert_eq!(ack2["seq"], 2, "项目内 max+1");
}

/// 空内容 → 400；超长 → 400（不落库）
#[tokio::test]
async fn ingest_rejects_blank_and_overlong_content() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = seed_project(&db).await;
    let router = app(db.clone(), Some(TOKEN));

    let resp = post_transcript(&router, project_id, json!({"content": "   "})).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let overlong = "超".repeat(20001);
    let resp = post_transcript(&router, project_id, json!({"content": overlong})).await;
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "超上限直接 400，不静默截断"
    );

    let count = FragmentEntity::find()
        .filter(FragmentColumn::ProjectId.eq(project_id))
        .count(&*db)
        .await
        .expect("计数");
    assert_eq!(count, 0, "非法上行不落库");
}

/// 不存在的项目 → 404
#[tokio::test]
async fn ingest_rejects_missing_project() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let router = app(db.clone(), Some(TOKEN));
    let resp = post_transcript(&router, next_id(), json!({"content": "片段"})).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

/// 缺失/错误 token → 401
#[tokio::test]
async fn missing_or_wrong_token_is_unauthorized() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = seed_project(&db).await;
    let router = app(db.clone(), Some(TOKEN));

    let no_auth = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/mobile/projects/{project_id}/meeting/transcript"
                ))
                .header("content-type", "application/json")
                .body(Body::from(json!({"content": "片段"}).to_string()))
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(no_auth.status(), StatusCode::UNAUTHORIZED, "缺 Bearer 头");

    let wrong = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/mobile/projects/{project_id}/meeting/transcript"
                ))
                .header("content-type", "application/json")
                .header("authorization", "Bearer wrong-token")
                .body(Body::from(json!({"content": "片段"}).to_string()))
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED, "token 不匹配");
}

/// 未配置 token → 503（忘配即禁用，绝不裸奔）
#[tokio::test]
async fn unconfigured_token_returns_service_unavailable() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = seed_project(&db).await;
    let router = app(db.clone(), None);
    let resp = post_transcript(&router, project_id, json!({"content": "片段"})).await;
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

/// token 只挂 /api/mobile：现有 /api 路由不带 token 也放行
#[tokio::test]
async fn main_api_routes_bypass_token_middleware() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let router = app(db.clone(), Some(TOKEN));
    let resp = router
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/projects")
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "现有前端 API 不受 token 中间件约束"
    );
}
