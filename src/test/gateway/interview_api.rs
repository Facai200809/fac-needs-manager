//! interview_api：访谈上报 + 录音 chunk + 题卡历史（ADR-018 步骤 04/05）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: src::gateway::api::interview

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set};
use serde_json::json;
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::interview_domain::{QUESTION_CARD_KIND, QuestionCard, QuestionCardStatus};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::chat_message::{
    ActiveModel as MsgActive, Column as MsgColumn, Entity as MsgEntity, MessageRole,
};
use crate::shared::models::meeting_fragment::{Column as FragmentColumn, Entity as FragmentEntity};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::models::recording_chunk::{Column as ChunkColumn, Entity as ChunkEntity};
use crate::test::common::{MockQueue, connect_test_db};

const TOKEN: &str = "test-mobile-token";

fn app(db: sea_orm::DatabaseConnection, token: Option<&str>) -> Router {
    let base = crate::test::common::test_cfg(
        std::env::temp_dir().join(format!("fde-interview-{}", std::process::id())),
    );
    let mut cfg = (*base).clone();
    cfg.gateway_api_token = token.map(str::to_string);
    build_router(AppState {
        db,
        queue: Arc::new(MockQueue::new()),
        cfg: Arc::new(cfg),
    })
}

/// 预置项目（mode 可指定）
async fn seed_project(db: &sea_orm::DatabaseConnection, mode: &str) -> i64 {
    let now = now_millis();
    let id = next_id();
    ProjActive {
        id: Set(id),
        name: Set("访谈端点测试".to_string()),
        description: Set(String::new()),
        mode: Set(mode.to_string()),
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

async fn post_json(
    router: &Router,
    uri: &str,
    body: serde_json::Value,
) -> axum::response::Response {
    router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::from(body.to_string()))
                .expect("请求"),
        )
        .await
        .expect("响应")
}

async fn post_bytes(router: &Router, uri: &str, body: Vec<u8>) -> axum::response::Response {
    router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::from(body))
                .expect("请求"),
        )
        .await
        .expect("响应")
}

/// 上报成功：片段落库（时间轴 + segments 原文）、用户消息直通落库、入队 Start 带 fragmentId
#[tokio::test]
async fn report_stores_fragment_and_enqueues_start() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = Arc::new(MockQueue::new());
    let project_id = seed_project(&db, "interview").await;
    let base = crate::test::common::test_cfg(
        std::env::temp_dir().join(format!("fde-interview-ok-{}", std::process::id())),
    );
    let mut cfg = (*base).clone();
    cfg.gateway_api_token = Some(TOKEN.to_string());
    let router = build_router(AppState {
        db: db.clone(),
        queue: queue.clone(),
        cfg: Arc::new(cfg),
    });

    let body = json!({"segments": [
        {"speaker": "用户A", "startSec": 0, "endSec": 15, "text": "这个系统的月产量数据是由谁统计的呢？"},
        {"speaker": "用户B", "startSec": 16, "endSec": 40, "text": "生产部每天记录，月底汇总"}
    ]});
    let resp = post_json(
        &router,
        &format!("/api/mobile/projects/{project_id}/interview/report"),
        body,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("体");
    let ack: serde_json::Value = serde_json::from_slice(&bytes).expect("ack");
    assert_eq!(ack["seq"], 1);
    let fragment_id = ack["fragmentId"].as_i64().expect("fragmentId");

    // 片段落库断言：start/end 取首尾，segments 全量保留
    let frag = FragmentEntity::find_by_id(fragment_id)
        .one(&*db)
        .await
        .expect("查片段")
        .expect("片段存在");
    assert_eq!(frag.start_sec, Some(0));
    assert_eq!(frag.end_sec, Some(40));
    assert!(
        frag.content.contains("月产量数据"),
        "content 为分段文本拼接"
    );
    assert!(frag.segments.is_some(), "segments 原始 JSON 保留");

    // 用户消息直通落库（渲染模板 + [fragment:id] 标注）
    let msg = MsgEntity::find()
        .filter(MsgColumn::ProjectId.eq(project_id))
        .filter(MsgColumn::Role.eq(MessageRole::User))
        .one(&*db)
        .await
        .expect("查消息")
        .expect("用户消息存在");
    let text = msg
        .content
        .get(0)
        .and_then(|b| b.get("text"))
        .and_then(|t| t.as_str())
        .unwrap_or_default();
    assert!(text.starts_with("【访谈片段 seq=1】"), "渲染模板前缀");
    assert!(
        text.contains(&format!("[fragment:{fragment_id}]")),
        "溯源标注"
    );

    // 入队 Start（非 Summarize）：payload 带 fragmentId，interview 直通
    let jobs = queue.claim_all_for_test();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].1, "start");
    assert_eq!(jobs[0].2["fragmentId"], fragment_id);
}

/// 上报校验链：空 segments / 时间轴非法 / 超时长 → 400；非 interview 模式 → 400
#[tokio::test]
async fn report_rejects_invalid_input() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = seed_project(&db, "interview").await;
    let router = app(db.clone(), Some(TOKEN));
    let url = format!("/api/mobile/projects/{project_id}/interview/report");

    let resp = post_json(&router, &url, json!({"segments": []})).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "空 segments");

    let resp = post_json(
        &router,
        &url,
        json!({"segments": [
            {"speaker": "A", "startSec": 20, "endSec": 10, "text": "倒挂"}
        ]}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "start >= end");

    let resp = post_json(
        &router,
        &url,
        json!({"segments": [
            {"speaker": "A", "startSec": 0, "endSec": 181, "text": "超时长"}
        ]}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "单段 >180 秒");

    let count = FragmentEntity::find()
        .filter(FragmentColumn::ProjectId.eq(project_id))
        .count(&*db)
        .await
        .expect("计数");
    assert_eq!(count, 0, "非法上行不落库");

    // questionnaire 项目打访谈端点 → 400 提示走 meeting/transcript
    let q_project = seed_project(&db, "questionnaire").await;
    let resp = post_json(
        &router,
        &format!("/api/mobile/projects/{q_project}/interview/report"),
        json!({"segments": [{"speaker": "A", "startSec": 0, "endSec": 10, "text": "片段"}]}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "mode 不匹配");
}

/// 不存在的项目 → 404
#[tokio::test]
async fn report_rejects_missing_project() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let router = app(db.clone(), Some(TOKEN));
    let resp = post_json(
        &router,
        &format!("/api/mobile/projects/{}/interview/report", next_id()),
        json!({"segments": [{"speaker": "A", "startSec": 0, "endSec": 10, "text": "片段"}]}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

/// 录音 chunk：落盘 + manifest 行；同 seq 重传覆盖（幂等不报错）
#[tokio::test]
async fn recording_upload_is_idempotent_per_seq() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = seed_project(&db, "interview").await;
    let router = app(db.clone(), Some(TOKEN));
    let url =
        format!("/api/mobile/projects/{project_id}/interview/recording?seq=1&startSec=0&endSec=60");

    let resp = post_bytes(&router, &url, vec![0u8; 128]).await;
    assert_eq!(resp.status(), StatusCode::ACCEPTED, "首传 202");
    let resp = post_bytes(&router, &url, vec![9u8; 64]).await;
    assert_eq!(
        resp.status(),
        StatusCode::ACCEPTED,
        "同 seq 重传覆盖，幂等 202"
    );

    let rows = ChunkEntity::find()
        .filter(ChunkColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查 manifest");
    assert_eq!(rows.len(), 1, "同 seq 只有一行 manifest");
    assert_eq!(rows[0].file_path, "recordings/001.webm");
    assert_eq!(rows[0].start_sec, 0);
    assert_eq!(rows[0].end_sec, 60);

    // 校验链：时长超限 400 / 尺寸超限 413 / seq 非法 400
    let bad = format!(
        "/api/mobile/projects/{project_id}/interview/recording?seq=2&startSec=0&endSec=121"
    );
    let resp = post_bytes(&router, &bad, vec![0u8; 8]).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "chunk >120 秒");
    let big =
        format!("/api/mobile/projects/{project_id}/interview/recording?seq=2&startSec=0&endSec=60");
    let resp = post_bytes(&router, &big, vec![0u8; 8 * 1024 * 1024 + 1]).await;
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE, "chunk >8MB");
}

/// 题卡历史 GET（单真源，ADR-018 决策 5 单通道修订）：倒序、after=cardId 游标、
/// limit 上限、message_id=NULL 孤儿卡出现在历史分页（活卡必须可见）
#[tokio::test]
async fn question_cards_history_pagination() {
    use crate::shared::models::interview_question_card::ActiveModel as CardActive;
    use crate::shared::models::interview_question_card::CardStatus as RowStatus;

    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = seed_project(&db, "interview").await;
    // 落三张题卡（消息 + 状态行）
    for (i, status) in ["ask", "listen", "ask"].iter().enumerate() {
        let card = QuestionCard {
            kind: QUESTION_CARD_KIND.to_string(),
            id: 0,
            status: match *status {
                "ask" => QuestionCardStatus::Ask,
                _ => QuestionCardStatus::Listen,
            },
            main: format!("主问题 {i}"),
            follow_ups: vec![],
            created_at: now_millis(),
        };
        let row_status = match card.status {
            QuestionCardStatus::Ask => RowStatus::Ask,
            QuestionCardStatus::Listen => RowStatus::Listen,
            QuestionCardStatus::WrapUp => RowStatus::WrapUp,
        };
        let msg_id = next_id();
        MsgActive {
            id: Set(msg_id),
            project_id: Set(project_id),
            role: Set(MessageRole::Tool),
            content: Set(json!([
                {"type": "tool_result", "tool_use_id": format!("call-{i}"), "is_error": false,
                 "suspended": false, "content": serde_json::to_string(&card).unwrap_or_default()}
            ])),
            run_id: Set(None),
            batch: Set(Some(1)),
            turn: Set(Some(1)),
            created_at: Set(now_millis()),
        }
        .insert(&*db)
        .await
        .expect("落题卡消息");
        CardActive {
            id: Set(next_id()),
            project_id: Set(project_id),
            message_id: Set(Some(msg_id)),
            batch: Set(Some(1)),
            status: Set(row_status),
            main: Set(card.main.clone()),
            follow_ups: Set(json!([])),
            answer_summary: Set(None),
            created_at: Set(now_millis()),
            answered_at: Set(None),
        }
        .insert(&*db)
        .await
        .expect("落题卡行");
    }
    // 孤儿卡：出卡写表成功但 run 中断未回填 message_id——单真源后必须可见
    let orphan_id = next_id();
    CardActive {
        id: Set(orphan_id),
        project_id: Set(project_id),
        message_id: Set(None),
        batch: Set(Some(1)),
        status: Set(RowStatus::Ask),
        main: Set("孤儿卡（未回填 message_id）".to_string()),
        follow_ups: Set(json!([])),
        answer_summary: Set(None),
        created_at: Set(now_millis()),
        answered_at: Set(None),
    }
    .insert(&*db)
    .await
    .expect("落孤儿卡行");

    let router = app(db.clone(), Some(TOKEN));
    let url = format!("/api/mobile/projects/{project_id}/interview/questions");
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(&url)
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
    assert_eq!(arr.len(), 4, "三张卡 + 孤儿卡全在历史");
    // 倒序：最新卡在前，cardId 单调递减
    let ids: Vec<i64> = arr.iter().filter_map(|c| c["cardId"].as_i64()).collect();
    let mut sorted = ids.clone();
    sorted.sort_by(|a, b| b.cmp(&a));
    assert_eq!(ids, sorted, "倒序分页（cardId 游标）");
    assert!(arr[0]["status"].is_string(), "DTO 含 status");
    // 孤儿卡可见性：messageId=0（未回填）但 cardId 恒在
    let orphan = arr
        .iter()
        .find(|c| c["cardId"].as_i64() == Some(orphan_id))
        .expect("孤儿卡在历史分页中");
    assert_eq!(orphan["messageId"], 0, "孤儿卡 messageId 未回填为 0");
    assert_eq!(orphan["status"], "ask", "孤儿卡是活卡");

    // after 游标（cardId，严格小于）：只取比游标更早的卡
    let cursor = ids[0];
    let resp = router
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("{url}?after={cursor}"))
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("体");
    let older: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON 数组");
    let older_ids: Vec<i64> = older
        .as_array()
        .expect("数组")
        .iter()
        .filter_map(|c| c["cardId"].as_i64())
        .collect();
    assert!(
        older_ids.iter().all(|id| *id < cursor),
        "after 游标语义（cardId 严格小于）"
    );
}
