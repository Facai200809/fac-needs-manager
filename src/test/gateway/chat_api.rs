//! chat_api：发消息落库 + 入队断言（mock queue）/ waiting 态判定为 Resume
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::gateway::api::chat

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
use crate::shared::queue::JobQueue;
use crate::test::common::{MockQueue, connect_test_db};

fn app(db: sea_orm::DatabaseConnection, queue: Arc<dyn JobQueue>) -> Router {
    build_router(AppState {
        db,
        queue,
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-chat-{}", std::process::id())),
        ),
    })
}

async fn post_chat(router: Router, project_id: i64, content: &str) -> axum::response::Response {
    router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/projects/{project_id}/chat"))
                .header("content-type", "application/json")
                .body(Body::from(json!({ "content": content }).to_string()))
                .expect("请求"),
        )
        .await
        .expect("响应")
}

#[tokio::test]
async fn chat_to_missing_project_returns_404() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = Arc::new(MockQueue::new());
    let router = app(db.clone(), queue.clone());

    // 建项目
    let now = now_millis();
    crate::shared::models::project::ActiveModel {
        id: Set(next_id()),
        name: Set("chat 测试".to_string()),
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

    let resp = post_chat(router, 1, "我要进销存").await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND, "用错项目 id 应 404");
}

#[tokio::test]
async fn chat_persists_message_and_enqueues_start() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = Arc::new(MockQueue::new());
    let router = app(db.clone(), queue.clone());

    let now = now_millis();
    let project_id = next_id();
    crate::shared::models::project::ActiveModel {
        id: Set(project_id),
        name: Set("chat 测试".to_string()),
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

    let resp = post_chat(router, project_id, "我要进销存").await;
    assert_eq!(resp.status(), StatusCode::ACCEPTED, "发消息应 202");
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let ack: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    assert_eq!(ack["projectId"], project_id);
    assert_eq!(ack["jobKind"], "start");

    // 入队断言：Start job，payload 含 content 与 batch=1
    let jobs = queue.claim_all_for_test();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].1, "start");
    assert_eq!(jobs[0].2["content"], "我要进销存");
    assert_eq!(jobs[0].2["batch"], 1);

    // 消息落库断言：role=user，batch=1，turn=None
    let msgs = MsgEntity::find()
        .filter(MsgColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查询消息");
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].batch, Some(1));
    assert_eq!(msgs[0].turn, None);
    assert_eq!(msgs[0].content[0]["text"], "我要进销存");
}

#[tokio::test]
async fn waiting_run_resumes_with_decisions() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = Arc::new(MockQueue::new());
    let router = app(db.clone(), queue.clone());

    let now = now_millis();
    let project_id = next_id();
    crate::shared::models::project::ActiveModel {
        id: Set(project_id),
        name: Set("chat waiting".to_string()),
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

    // 预置 waiting run（batch=3，含 2 个挂起调用）
    RunActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        status: Set("waiting".to_string()),
        batch: Set(3),
        turn: Set(2),
        total_turns: Set(24),
        cost_cny: Set(0.02),
        state: Set(Some(json!({"suspendedCalls": [
            {"toolUseId": "call-a", "toolName": "ask_user", "args": {}},
            {"toolUseId": "call-b", "toolName": "ask_user", "args": {}}
        ]}))),
        summary: Set(None),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("预置 waiting run");

    let resp = post_chat(router, project_id, "外部客户").await;
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let ack: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    assert_eq!(ack["jobKind"], "resume", "waiting 态应判定为 Resume");

    // Resume payload：decisions 全部置空（文本不再充当答卷）+ deferredInput 携带原文
    // （deferredInput 带 [msg:{id}] 前缀，溯源 ref_id 可见性管道，见 commit d8de1b8）
    let jobs = queue.claim_all_for_test();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].1, "resume");
    let decisions = jobs[0].2["decisions"].as_array().expect("decisions 数组");
    assert_eq!(decisions.len(), 2);
    assert!(decisions.iter().all(|d| d["value"].is_null()));
    let deferred = jobs[0].2["deferredInput"]
        .as_str()
        .expect("deferredInput 字符串");
    assert!(
        deferred.starts_with("[msg:"),
        "Resume 输入带 msg id 前缀：{deferred}"
    );
    assert!(
        deferred.ends_with("外部客户"),
        "deferredInput 携带原文：{deferred}"
    );

    // 答复消息 batch=None（checkpoint 恢复不加载）
    let msgs = MsgEntity::find()
        .filter(MsgColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查询消息");
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].batch, None, "Resume 答复消息 batch 应为 None");
}
