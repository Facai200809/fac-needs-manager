//! projects_api：创建（含附件落 workspace）/ 列表 / 详情
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::gateway::api::projects

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::queue::JobQueue;
use crate::test::common::{MockQueue, connect_test_db};

fn app(db: sea_orm::DatabaseConnection, queue: Arc<dyn JobQueue>) -> Router {
    build_router(AppState {
        db,
        queue,
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-gw-{}", std::process::id())),
        ),
    })
}

/// multipart 请求体（含附件字段）
fn multipart_body() -> (axum::http::HeaderValue, String) {
    let boundary = "testfdeboundary";
    let body = format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\n测试项目A\r\n\
         --{b}\r\nContent-Disposition: form-data; name=\"description\"\r\n\r\n进销存系统\r\n\
         --{b}\r\nContent-Disposition: form-data; name=\"attachments\"; filename=\"notes.txt\"\r\n\
         Content-Type: text/plain\r\n\r\n客户原始需求文本\r\n\
         --{b}--\r\n",
        b = boundary
    );
    (
        axum::http::HeaderValue::from_str(&format!("multipart/form-data; boundary={boundary}"))
            .expect("content-type"),
        body,
    )
}

#[tokio::test]
async fn create_list_get_project_flow() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = Arc::new(MockQueue::new());
    let router = app(db.clone(), queue.clone());
    let (content_type, body) = multipart_body();

    // 创建
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/projects")
                .header("content-type", content_type)
                .body(Body::from(body))
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let created: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    let project_id = created["id"].as_i64().expect("id");
    assert_eq!(created["name"], "测试项目A");

    // 附件落 workspace：uploads/notes.txt
    let ws_root = std::env::temp_dir().join(format!("fde-gw-{}", std::process::id()));
    let uploaded = ws_root
        .join(format!("project-{project_id}"))
        .join("uploads")
        .join("notes.txt");
    assert!(uploaded.exists(), "附件应落工作空间: {:?}", uploaded);
    let content = std::fs::read_to_string(&uploaded).expect("读附件");
    assert_eq!(content, "客户原始需求文本");

    // 列表
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/projects")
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
    assert!(
        list.as_array()
            .expect("数组")
            .iter()
            .any(|p| p["id"] == project_id),
        "列表应含新建项目"
    );

    // 详情
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{project_id}"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let detail: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    assert_eq!(detail["description"], "进销存系统");

    // 不存在 → 404
    let resp = router
        .oneshot(
            Request::builder()
                .uri("/api/projects/999999")
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    std::fs::remove_dir_all(&ws_root).ok();
}

#[tokio::test]
async fn create_project_requires_name() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = Arc::new(MockQueue::new());
    let router = app(db.clone(), queue);
    let boundary = "testfdeboundary";
    let body = format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\n \r\n--{b}--\r\n",
        b = boundary
    );
    let resp = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/projects")
                .header(
                    "content-type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(body))
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "空 name 应 400");
}
