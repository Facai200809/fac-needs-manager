//! sse_stream：历史回放完整 / Last-Event-ID 补拉 / NOTIFY 事件实时送达
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::gateway::sse

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use sea_orm::{ActiveModelTrait, Set};
use serde_json::json;
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::events::{RunEvent, notify_event};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::chat_message::{ActiveModel as MsgActive, MessageRole};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::queue::JobQueue;
use crate::test::common::{MockQueue, connect_test_db};

fn app(db: sea_orm::DatabaseConnection) -> axum::Router {
    build_router(AppState {
        db,
        queue: Arc::new(MockQueue::new()) as Arc<dyn JobQueue>,
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-sse-{}", std::process::id())),
        ),
    })
}

/// 预置项目 + 2 条消息，返回 (project_id, msg_ids)
async fn seed(db: &sea_orm::DatabaseConnection) -> (i64, Vec<i64>) {
    let now = now_millis();
    let project_id = next_id();
    ProjActive {
        id: Set(project_id),
        name: Set("sse 测试".to_string()),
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

    let mut ids = Vec::new();
    for (i, text) in ["客户：我要进销存", "助手：好的"].into_iter().enumerate() {
        let m = MsgActive {
            id: Set(next_id()),
            project_id: Set(project_id),
            role: Set(if i == 0 {
                MessageRole::User
            } else {
                MessageRole::Assistant
            }),
            content: Set(json!([{ "type": "text", "text": text }])),
            run_id: Set(None),
            batch: Set(Some(1)),
            turn: Set(if i == 0 { None } else { Some(1) }),
            created_at: Set(now + i as i64),
        }
        .insert(db)
        .await
        .expect("插消息");
        ids.push(m.id);
    }
    (project_id, ids)
}

/// 读取 SSE 响应的 N 个事件帧（event 名 + data）
async fn read_events(resp: axum::response::Response, n: usize, timeout_ms: u64) -> Vec<String> {
    let mut body = resp.into_body();
    let mut events = Vec::new();
    for _ in 0..n {
        let frame = tokio::time::timeout(Duration::from_millis(timeout_ms), body.frame()).await;
        match frame {
            Ok(Some(Ok(frame))) => {
                if let Ok(data) = frame.into_data() {
                    events.push(String::from_utf8_lossy(&data).to_string());
                }
            }
            _ => break,
        }
    }
    events
}

#[tokio::test]
async fn stream_replays_history_then_delivers_notify() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, _ids) = seed(&db).await;
    let router = app(db.clone());

    // 请求 SSE
    let resp = router
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{project_id}/stream"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::OK);
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    assert!(
        content_type.starts_with("text/event-stream"),
        "SSE content-type: {content_type}"
    );

    // 异步投递一个 NOTIFY 事件（回放帧读出后应能收到实时帧）
    let db2 = db.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let _ = notify_event(
            &db2,
            &RunEvent {
                project_id,
                kind: "agent_delta".to_string(),
                payload: json!({ "kind": "text", "text": "实时增量" }),
            },
        )
        .await;
    });

    // 读回放（2 条消息）+ 实时（1 条 delta）；超时容忍
    let events = read_events(resp, 4, 3000).await;
    let all = events.join("\n");
    assert!(all.contains("客户：我要进销存"), "回放应含消息1: {all}");
    assert!(all.contains("助手：好的"), "回放应含消息2: {all}");
    assert!(all.contains("实时增量"), "NOTIFY 事件应实时送达: {all}");
}

#[tokio::test]
async fn stream_replays_history_exceeding_channel_capacity() {
    // 回归：历史条数 > 64（旧实现经有界 channel 预写入会在 handler 内死锁，
    // 响应头发不出去）；现回放惰性拼接，任意条数都能立即返回并完整回放
    let Some(db) = connect_test_db().await else {
        return;
    };
    let now = now_millis();
    let project_id = next_id();
    ProjActive {
        id: Set(project_id),
        name: Set("sse 容量回归".to_string()),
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

    let total = 70usize;
    for i in 0..total {
        MsgActive {
            id: Set(next_id()),
            project_id: Set(project_id),
            role: Set(MessageRole::User),
            content: Set(json!([{ "type": "text", "text": format!("消息{i}") }])),
            run_id: Set(None),
            batch: Set(Some(1)),
            turn: Set(None),
            created_at: Set(now + i as i64),
        }
        .insert(&*db)
        .await
        .expect("插消息");
    }

    let router = app(db.clone());
    let resp = router
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{project_id}/stream"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应（历史超容量时不应死锁）");
    assert_eq!(resp.status(), StatusCode::OK);
    let events = read_events(resp, total + 2, 3000).await;
    let all = events.join("\n");
    assert!(all.contains("消息0"), "回放应含第一条: {all}");
    assert!(
        all.contains(&format!("消息{}", total - 1)),
        "回放应含最后一条: {all}"
    );
}

#[tokio::test]
async fn last_event_id_pulls_only_later_messages() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, ids) = seed(&db).await;
    let router = app(db.clone());

    // Last-Event-ID = 第一条消息 id → 只补拉第二条
    let resp = router
        .oneshot(
            Request::builder()
                .uri(format!("/api/projects/{project_id}/stream"))
                .header("Last-Event-ID", ids[0].to_string())
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::OK);
    let events = read_events(resp, 3, 1500).await;
    let all = events.join("\n");
    assert!(
        !all.contains("客户：我要进销存"),
        "补拉不应含已见消息: {all}"
    );
    assert!(all.contains("助手：好的"), "补拉应含后续消息: {all}");
}
