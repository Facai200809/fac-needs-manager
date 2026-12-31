//! baselines_api：快照列表 / 详情（diff 已存表）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::gateway::api::baselines

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sea_orm::{ActiveModelTrait, Set};
use serde_json::json;
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::baseline::{ActiveModel as BaselineActive, BaselineStatus};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::queue::JobQueue;
use crate::test::common::{MockQueue, connect_test_db};

fn app(db: sea_orm::DatabaseConnection) -> Router {
    build_router(AppState {
        db,
        queue: Arc::new(MockQueue::new()) as Arc<dyn JobQueue>,
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-bl-{}", std::process::id())),
        ),
    })
}

#[tokio::test]
async fn baseline_list_and_detail() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let now = now_millis();
    let project_id = next_id();
    ProjActive {
        id: Set(project_id),
        name: Set("基线测试".to_string()),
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

    let baseline_id = next_id();
    BaselineActive {
        id: Set(baseline_id),
        project_id: Set(project_id),
        version_no: Set(1),
        snapshot: Set(json!([{ "title": "库存盘点", "version": 1 }])),
        diff_from: Set(None),
        status: Set(BaselineStatus::Open),
        created_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("建基线");

    let router = app(db.clone());

    // 列表
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{project_id}/baselines"))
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
    assert_eq!(arr[0]["versionNo"], 1);
    assert_eq!(arr[0]["status"], "open", "列表带 status");
    assert!(arr[0]["snapshot"].is_array(), "snapshot 应为数组");
    assert!(arr[0]["items"].is_array(), "列表带变更登记 items");
    assert_eq!(arr[0]["pendingCount"], 0, "pendingCount 现算（无条目）");

    // 详情
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/projects/{project_id}/baselines/{baseline_id}"
                ))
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
    assert_eq!(detail["snapshot"][0]["title"], "库存盘点");

    // 不存在 → 404
    let resp = router
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{project_id}/baselines/999999"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}
