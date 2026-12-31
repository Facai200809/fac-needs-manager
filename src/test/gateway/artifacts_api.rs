//! artifacts_api：产物列表 + 预览文件流（ADR-012）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::gateway::api::artifacts

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sea_orm::{ActiveModelTrait, Set};
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::models::artifact::{ActiveModel as ArtifactActive, ArtifactType};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::queue::JobQueue;
use crate::shared::workspace_fs::WorkspaceFs;
use crate::test::common::{MockQueue, connect_test_db, test_cfg};

fn app(db: sea_orm::DatabaseConnection, ws_root: std::path::PathBuf) -> Router {
    build_router(AppState {
        db,
        queue: Arc::new(MockQueue::new()) as Arc<dyn JobQueue>,
        cfg: test_cfg(ws_root),
    })
}

/// 种产物行 + 落产物文件（同一路径，保证文件接口可读）
async fn seed_artifact(db: &sea_orm::DatabaseConnection, ws: &WorkspaceFs, project_id: i64) -> i64 {
    let now = now_millis();
    let rel = "artifacts/需求规格说明书/2025年12月4日-baseline1.md";
    ws.write(rel, "# 需求规格说明书\n\n正文".as_bytes())
        .await
        .expect("落产物文件");
    ArtifactActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        baseline_id: Set(next_id()),
        artifact_type: Set(ArtifactType::Specification),
        relative_path: Set(rel.to_string()),
        file_name: Set("需求规格说明书.md".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("种产物行")
    .id
}

#[tokio::test]
async fn artifact_list_and_file_stream() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let ws_root = std::env::temp_dir().join(format!("fde-artifacts-api-{project_id}"));
    let ws = WorkspaceFs::open(&ws_root, project_id);
    let artifact_id = seed_artifact(&db, &ws, project_id).await;

    let router = app(db.clone(), ws_root.clone());

    // 列表：camelCase + typeLabel
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{project_id}/artifacts"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let list: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    let arr = list.as_array().expect("数组");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["artifactType"], "srs");
    assert_eq!(arr[0]["typeLabel"], "需求规格说明书");
    assert_eq!(arr[0]["fileName"], "需求规格说明书.md");
    assert_eq!(
        arr[0]["baselineVersionNo"], 0,
        "无基线行时兜底 0（测试未种基线）"
    );

    // 文件流：200 + Content-Type 推断 + inline
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/projects/{project_id}/artifacts/{artifact_id}/file"
                ))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()["content-type"],
        "text/markdown",
        "md 扩展名推断"
    );
    assert!(
        resp.headers()["content-disposition"]
            .to_str()
            .expect("头")
            .starts_with("inline"),
        "预览应为内联"
    );
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读文件体");
    assert!(
        bytes.starts_with("# 需求规格说明书".as_bytes()),
        "文件内容原样透出"
    );

    // 不存在 → 404
    let resp = router
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{project_id}/artifacts/999999/file"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}
