//! interview_sse：题卡 SSE 信号流（ADR-018 决策 5 单通道修订）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: src::gateway::sse::question_card_stream
//! 单通道语义：回放段为空；实时段只转发 question_cards_changed 空 payload
//! 信号（零 DB 查询），数据一律 GET /interview/questions 单真源。

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use sea_orm::{ActiveModelTrait, Set};
use serde_json::json;
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::events::{EV_QUESTION_CARDS_CHANGED, RunEvent, notify_event};
use crate::shared::interview_domain::{MODE_INTERVIEW, QUESTION_CARD_KIND};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::chat_message::{ActiveModel as MsgActive, MessageRole};
use crate::shared::models::interview_question_card::{ActiveModel as CardActive, CardStatus};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::queue::JobQueue;
use crate::test::common::{MockQueue, connect_test_db};

const TOKEN: &str = "test-mobile-token";

fn app(db: sea_orm::DatabaseConnection) -> axum::Router {
    let mut cfg = (*crate::test::common::test_cfg(
        std::env::temp_dir().join(format!("fde-interview-sse-{}", std::process::id())),
    ))
    .clone();
    cfg.gateway_api_token = Some(TOKEN.to_string());
    build_router(AppState {
        db,
        queue: Arc::new(MockQueue::new()) as Arc<dyn JobQueue>,
        cfg: Arc::new(cfg),
    })
}

/// 预置 interview 项目
async fn seed_project(db: &sea_orm::DatabaseConnection) -> i64 {
    let now = now_millis();
    let id = next_id();
    ProjActive {
        id: Set(id),
        name: Set("题卡 SSE 测试".to_string()),
        description: Set(String::new()),
        mode: Set(MODE_INTERVIEW.to_string()),
        speaker_map: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        deleted_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建项目");
    id
}

/// 落一张题卡：消息（tool_result 卡 JSON 带 id）+ 状态表行，返回 (cardId, messageId)
async fn seed_card(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    status: CardStatus,
    main: &str,
    answer_summary: Option<String>,
) -> (i64, i64) {
    let card_id = next_id();
    let msg_id = next_id();
    let card_json = json!({
        "kind": QUESTION_CARD_KIND,
        "id": card_id,
        "status": match status { CardStatus::Ask => "ask", CardStatus::Listen => "listen", _ => "wrap_up" },
        "main": main,
        "followUps": [],
        "createdAt": now_millis(),
    });
    MsgActive {
        id: Set(msg_id),
        project_id: Set(project_id),
        role: Set(MessageRole::Tool),
        content: Set(json!([
            {"type": "tool_result", "tool_use_id": format!("call-{msg_id}"), "is_error": false,
             "suspended": false, "content": serde_json::to_string(&card_json).unwrap_or_default()}
        ])),
        run_id: Set(None),
        batch: Set(Some(1)),
        turn: Set(Some(1)),
        created_at: Set(now_millis()),
    }
    .insert(db)
    .await
    .expect("落题卡消息");
    CardActive {
        id: Set(card_id),
        project_id: Set(project_id),
        message_id: Set(Some(msg_id)),
        batch: Set(Some(1)),
        status: Set(status),
        main: Set(main.to_string()),
        follow_ups: Set(json!([])),
        answer_summary: Set(answer_summary),
        created_at: Set(now_millis()),
        answered_at: Set(None),
    }
    .insert(db)
    .await
    .expect("落题卡行");
    (card_id, msg_id)
}

/// 读取 SSE 响应的前 N 个 data 帧（data 原文；frame data 即事件体）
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

async fn open_stream(router: axum::Router, project_id: i64) -> axum::response::Response {
    router
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/mobile/projects/{project_id}/stream/questions"
                ))
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应")
}

/// 读取 SSE 帧并连同事件名一起收集（event 行 + data 行）
async fn read_named_events(
    resp: axum::response::Response,
    n: usize,
    timeout_ms: u64,
) -> Vec<(String, String)> {
    let mut body = resp.into_body();
    let mut out = Vec::new();
    for _ in 0..n {
        let frame = tokio::time::timeout(Duration::from_millis(timeout_ms), body.frame()).await;
        match frame {
            Ok(Some(Ok(frame))) => {
                let chunk =
                    String::from_utf8_lossy(&frame.into_data().unwrap_or_default()).to_string();
                let mut event = String::new();
                let mut data = String::new();
                for line in chunk.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        event = v.trim().to_string();
                    }
                    if let Some(v) = line.strip_prefix("data:") {
                        data = v.trim().to_string();
                    }
                }
                out.push((event, data));
            }
            _ => break,
        }
    }
    out
}

/// 回放段为空：不 NOTIFY 时流上无任何 data 帧（信号流不做队列快照回放）
#[tokio::test]
async fn question_stream_replay_is_empty() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = seed_project(&db).await;
    seed_card(&db, project_id, CardStatus::Ask, "未闭合问题", None).await;

    let router = app(db.clone());
    let resp = open_stream(router, project_id).await;
    assert_eq!(resp.status(), StatusCode::OK);
    // 500ms 内不应有任何事件帧（旧语义此处会回放未闭合队列）
    let events = read_events(resp, 1, 500).await;
    assert!(
        events.is_empty(),
        "回放段必须为空（单通道：数据只在 GET）: {events:?}"
    );
}

/// 实时段只转发信号：NOTIFY EV_QUESTION_CARDS_CHANGED → SSE 原样转发
/// question_cards_changed + 固定空 payload "{}"（不经 DB 富化）
#[tokio::test]
async fn question_stream_forwards_signal_with_empty_payload() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = seed_project(&db).await;

    let router = app(db.clone());
    let resp = open_stream(router, project_id).await;
    assert_eq!(resp.status(), StatusCode::OK);

    // 异步投递信号（回放段为空，读到的应为实时帧）
    let db2 = db.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let _ = notify_event(
            &db2,
            &RunEvent {
                project_id,
                kind: EV_QUESTION_CARDS_CHANGED.to_string(),
                payload: json!({}),
            },
        )
        .await;
    });

    let events = read_named_events(resp, 1, 3000).await;
    assert_eq!(events.len(), 1, "恰好一帧信号: {events:?}");
    assert_eq!(events[0].0, "question_cards_changed", "事件名即信号名");
    assert_eq!(events[0].1, "{}", "空 payload 固定转发，客户端不解析");
}

/// GET /interview/questions 倒序分页含全部卡（含孤儿卡），answered/answerSummary
/// 为表内真实状态；游标 after=cardId
#[tokio::test]
async fn question_history_get_covers_all_with_real_state() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = seed_project(&db).await;
    let ids: Vec<i64> = vec![
        seed_card(
            &db,
            project_id,
            CardStatus::Answered,
            "旧问题（已答）",
            Some("客户已确认".into()),
        )
        .await
        .0,
        seed_card(&db, project_id, CardStatus::Ask, "待问问题一", None)
            .await
            .0,
        seed_card(&db, project_id, CardStatus::WrapUp, "收尾卡", None)
            .await
            .0,
    ];

    let router = app(db.clone());
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/mobile/projects/{project_id}/interview/questions"
                ))
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("体");
    let cards: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON 数组");
    let arr = cards.as_array().expect("数组");
    assert_eq!(arr.len(), 3, "全部卡都在历史里（含已答卡）");
    let got_ids: Vec<i64> = arr.iter().filter_map(|c| c["cardId"].as_i64()).collect();
    let mut sorted = got_ids.clone();
    sorted.sort_by(|a, b| b.cmp(&a));
    assert_eq!(got_ids, sorted, "倒序分页（cardId 游标降序）");
    for id in &ids {
        assert!(got_ids.contains(id), "历史缺卡 {id}");
    }
    assert!(
        arr.iter().any(|c| c["status"] == "wrap_up"),
        "wrap_up 卡可追溯"
    );
    let field_of = |id: i64, field: &str| {
        arr.iter()
            .find(|c| c["cardId"].as_i64() == Some(id))
            .unwrap_or_else(|| panic!("卡 {id} 缺失"))
            .get(field)
            .cloned()
            // skip_serializing_if 跳过的键视为 null（answerSummary 未闭合时不序列化）
            .unwrap_or(serde_json::Value::Null)
    };
    assert!(
        field_of(ids[0], "answered").as_bool().unwrap(),
        "表内 answered 真实状态"
    );
    assert!(
        !field_of(ids[1], "answered").as_bool().unwrap(),
        "未闭合卡 answered=false"
    );
    assert!(
        !field_of(ids[2], "answered").as_bool().unwrap(),
        "wrap_up 卡 answered=false"
    );
    assert_eq!(
        field_of(ids[0], "answerSummary"),
        json!("客户已确认"),
        "答案摘要随行"
    );
    assert!(
        field_of(ids[1], "answerSummary").is_null(),
        "未闭合卡无 answerSummary 字段（skip null）"
    );
    // 无关项目隔离
    let other = seed_project(&db).await;
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/mobile/projects/{other}/interview/questions"))
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("体");
    let cards: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON 数组");
    assert_eq!(cards.as_array().expect("数组").len(), 0, "项目间隔离");
}
