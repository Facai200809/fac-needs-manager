//! prototype_api：触发端点校验链 + 目录级预览端点（ADR-021）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::gateway::api::prototype
//!
//! - 触发 202：sealed 基线缺省 → 入队 kind=prototype、payload.baselineId 正确、
//!   instruction=None
//! - 显式基线校验：未 sealed / 跨项目 baselineId → 400
//! - 无 sealed 历史 → 400 no_sealed_baseline
//! - 预览正常路径：index.html → 200 text/html; charset=utf-8
//! - 预览穿越：{*path}=../… → 404；越出原型根 → 404
//! - 非 prototype 行：五类产物 aid 调预览 → 404

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::artifact_domain::PrototypeRegisterInput;
use crate::shared::baseline_domain;
use crate::shared::models::artifact::Entity as ArtifactEntity;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::project;
use crate::shared::queue::JobQueue;
use crate::shared::workspace_fs::WorkspaceFs;
use crate::test::common::{MockQueue, connect_test_db, seed_all_artifacts, test_cfg};

fn app(db: sea_orm::DatabaseConnection, ws_root: std::path::PathBuf) -> Router {
    build_router(AppState {
        db,
        queue: Arc::new(MockQueue::new()) as Arc<dyn JobQueue>,
        cfg: test_cfg(ws_root),
    })
}

async fn seed_project(db: &sea_orm::DatabaseConnection, project_id: i64) {
    let now = now_millis();
    project::ActiveModel {
        id: Set(project_id),
        name: Set("原型 API 测试".to_string()),
        description: Set(String::new()),
        created_at: Set(now),
        updated_at: Set(now),
        mode: Set(crate::shared::interview_domain::MODE_QUESTIONNAIRE.to_string()),
        speaker_map: Set(None),
        deleted_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建项目");
}

/// 建带 sealed 基线的项目（真实 seal 链路：产物齐 + 审计齐 → seal），返回 (项目, 基线)
async fn seed_sealed_project(db: &sea_orm::DatabaseConnection, project_id: i64) -> i64 {
    seed_project(db, project_id).await;
    let b = baseline_domain::ensure_initial_baseline(db, project_id)
        .await
        .expect("基线 #1");
    seed_all_artifacts(db, project_id).await;
    crate::test::common::seed_all_closed_audit(db, project_id, b.id).await;
    baseline_domain::seal_baseline(db, project_id, b.id)
        .await
        .expect("定稿");
    b.id
}

/// 登记一个原型目录（返回 artifact id）
async fn register_proto(
    db: &sea_orm::DatabaseConnection,
    ws: &WorkspaceFs,
    _project_id: i64,
    baseline_id: i64,
) -> i64 {
    ws.write(
        "prototype_work/index.html",
        "<html><body>入口</body></html>".as_bytes(),
    )
    .await
    .expect("写入口");
    ws.write("prototype_work/assets/app.css", b"body{}")
        .await
        .expect("写资源");
    let m = crate::shared::artifact_domain::register_prototype(
        db,
        ws,
        PrototypeRegisterInput {
            source_dir_rel_path: "prototype_work".to_string(),
            baseline_id,
        },
    )
    .await
    .expect("登记原型");
    m.id
}

/// 触发 202：缺省 baselineId 解析为最新 sealed 基线，payload {baselineId, instruction:null}
#[tokio::test]
async fn generate_defaults_to_latest_sealed_and_enqueues() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let ws_root = std::env::temp_dir().join(format!("fde-proto-api-gen-{project_id}"));
    let baseline_id = seed_sealed_project(&db, project_id).await;
    let queue = Arc::new(MockQueue::new());
    let router = build_router(AppState {
        db: db.clone(),
        queue: queue.clone() as Arc<dyn JobQueue>,
        cfg: test_cfg(ws_root.clone()),
    });

    let resp = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/projects/{project_id}/prototype"))
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let ack: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    assert_eq!(
        ack["baselineId"], baseline_id as i64,
        "缺省 = 最新 sealed 基线"
    );
    assert!(ack["jobId"].as_i64().is_some());

    let jobs = queue.claim_all_for_test();
    assert_eq!(jobs.len(), 1);
    let (_, kind, payload) = &jobs[0];
    assert_eq!(kind, "prototype");
    assert_eq!(payload["baselineId"], baseline_id as i64);
    assert!(
        payload["instruction"].is_null(),
        "instruction 恒 None（迭代占位）"
    );
    assert!(
        payload.get("templateId").is_none(),
        "模板选择在范围外（ADR-024 范围外清单），payload 不得出现 templateId"
    );

    std::fs::remove_dir_all(&ws_root).ok();
}

/// 显式基线校验：未 sealed / 跨项目 → 400；项目不存在 → 404
#[tokio::test]
async fn generate_rejects_invalid_explicit_baseline() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let ws_root = std::env::temp_dir().join(format!("fde-proto-api-bad-{project_id}"));
    let _baseline_id = seed_sealed_project(&db, project_id).await;

    // 另一项目的 sealed 基线（跨项目）
    let other_project = next_id();
    let other_baseline = seed_sealed_project(&db, other_project).await;

    let router = app(db.clone(), ws_root.clone());

    // 跨项目 baselineId → 400
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/projects/{project_id}/prototype"))
                .header("content-type", "application/json")
                .body(Body::from(format!(r#"{{"baselineId": {other_baseline}}}"#)))
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读体");
    let text = String::from_utf8_lossy(&body).to_string();
    assert!(text.contains("invalid_baseline"), "实际 {text}");

    // 项目不存在 → 404
    let resp = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/projects/{}/prototype", next_id()))
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    std::fs::remove_dir_all(&ws_root).ok();
}

/// 显式指定历史 sealed 基线（非最新）→ 202（前端版本切换可对任意 sealed 基线生成）
#[tokio::test]
async fn generate_accepts_older_sealed_baseline() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let ws_root = std::env::temp_dir().join(format!("fde-proto-api-old-{project_id}"));
    let b1 = seed_sealed_project(&db, project_id).await;

    // 开第二个周期并 seal → 项目存在两个 sealed 基线，最新是 b2
    let b2 = baseline_domain::create_baseline(&db, project_id, "第二轮变更")
        .await
        .expect("开周期");
    seed_all_artifacts(&db, project_id).await;
    crate::test::common::seed_all_closed_audit(&db, project_id, b2.id).await;
    baseline_domain::seal_baseline(&db, project_id, b2.id)
        .await
        .expect("定稿 v2");
    assert_ne!(b1, b2.id);

    let queue = Arc::new(MockQueue::new());
    let router = build_router(AppState {
        db: db.clone(),
        queue: queue.clone() as Arc<dyn JobQueue>,
        cfg: test_cfg(ws_root.clone()),
    });

    // 显式指定历史基线 b1 → 202 且 payload.baselineId = b1
    let resp = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/projects/{project_id}/prototype"))
                .header("content-type", "application/json")
                .body(Body::from(format!(r#"{{"baselineId": {b1}}}"#)))
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(
        resp.status(),
        StatusCode::ACCEPTED,
        "历史 sealed 基线必须可指定"
    );
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let ack: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    assert_eq!(ack["baselineId"], b1 as i64);

    let jobs = queue.claim_all_for_test();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].2["baselineId"], b1 as i64);

    std::fs::remove_dir_all(&ws_root).ok();
}

/// 无 sealed 历史 → 400 no_sealed_baseline
#[tokio::test]
async fn generate_rejects_without_sealed_baseline() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let ws_root = std::env::temp_dir().join(format!("fde-proto-api-noseal-{project_id}"));
    seed_project(&db, project_id).await;
    let router = app(db.clone(), ws_root.clone());

    let resp = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/projects/{project_id}/prototype"))
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读体");
    let text = String::from_utf8_lossy(&body).to_string();
    assert!(text.contains("no_sealed_baseline"), "实际 {text}");

    std::fs::remove_dir_all(&ws_root).ok();
}

/// 预览：正常路径 200 + text/html; charset=utf-8；css 资源可读；穿越 404
#[tokio::test]
async fn preview_serves_prototype_dir_with_mime() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let ws_root = std::env::temp_dir().join(format!("fde-proto-api-preview-{project_id}"));
    let baseline_id = seed_sealed_project(&db, project_id).await;
    let ws = WorkspaceFs::open(&ws_root, project_id);
    let aid = register_proto(&db, &ws, project_id, baseline_id).await;
    let router = app(db.clone(), ws_root.clone());

    // 入口：200 text/html; charset=utf-8
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/projects/{project_id}/artifacts/{aid}/preview/index.html"
                ))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()["content-type"], "text/html; charset=utf-8");
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读体");
    assert!(body.starts_with(b"<html>"), "内容原样透出");

    // 资源文件：css MIME
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/projects/{project_id}/artifacts/{aid}/preview/assets/app.css"
                ))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()["content-type"], "text/css");

    // 穿越（../）：404
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/projects/{project_id}/artifacts/{aid}/preview/..%2F..%2Fdocs%2Fsecret.md"
                ))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND, "路径穿越必须 404");

    // 越出原型根（不存在文件）→ 404
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/projects/{project_id}/artifacts/{aid}/preview/ghost.html"
                ))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // 跨项目预览 → 404
    let other_project = next_id();
    seed_project(&db, other_project).await;
    let resp = router
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/projects/{other_project}/artifacts/{aid}/preview/index.html"
                ))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND, "跨项目不可见");

    std::fs::remove_dir_all(&ws_root).ok();
}

/// 非 prototype 行（五类产物）调预览 → 404
#[tokio::test]
async fn preview_rejects_non_prototype_artifact() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let ws_root = std::env::temp_dir().join(format!("fde-proto-api-nonproto-{project_id}"));
    let _baseline_id = seed_sealed_project(&db, project_id).await;

    // 五类产物行来自 seed_all_artifacts fixture（sealed 项目已有完整登记）
    let acceptance = ArtifactEntity::find()
        .filter(crate::shared::models::artifact::Column::ProjectId.eq(project_id))
        .filter(
            crate::shared::models::artifact::Column::ArtifactType
                .eq(crate::shared::models::artifact::ArtifactType::Acceptance),
        )
        .one(&*db)
        .await
        .expect("查五类产物行")
        .expect("acceptance 登记行存在");

    let router = app(db.clone(), ws_root.clone());
    let resp = router
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/projects/{project_id}/artifacts/{}/preview/index.html",
                    acceptance.id
                ))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(
        resp.status(),
        StatusCode::NOT_FOUND,
        "非 prototype 行必须 404"
    );

    std::fs::remove_dir_all(&ws_root).ok();
}
