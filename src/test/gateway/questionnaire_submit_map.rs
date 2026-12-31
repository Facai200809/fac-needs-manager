//! questionnaire_submit_map：提交侧下标直映射语义（ADR-016 决策 3）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: src::gateway::api::questionnaire::map_answer_to_original（经 submit 端点）

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::models::questionnaire_item::{
    ActiveModel as ItemActive, Column as ItemColumn, Entity as ItemEntity, ItemStatus,
};
use crate::shared::models::questionnaire_round::{
    ActiveModel as RoundActive, RoundPurpose, RoundStatus,
};
use crate::test::common::{MockQueue, connect_test_db};

fn app(db: sea_orm::DatabaseConnection) -> Router {
    build_router(AppState {
        db,
        queue: Arc::new(MockQueue::new()),
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-q-map-{}", std::process::id())),
        ),
    })
}

/// 预置：项目 + collecting 轮 + 单题（原版/人话版选项可配，无 run → 延续 run Start 受理路径）
async fn seed_round(
    db: &sea_orm::DatabaseConnection,
    options: Option<Vec<&str>>,
    display_options: Option<Vec<&str>>,
    multi_select: bool,
) -> (i64, i64) {
    let now = now_millis();
    let project_id = next_id();
    ProjActive {
        id: Set(project_id),
        name: Set("直映射测试".to_string()),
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

    let round_id = next_id();
    RoundActive {
        id: Set(round_id),
        project_id: Set(project_id),
        run_id: Set(next_id()),
        batch: Set(1),
        turn: Set(None),
        summary: Set(None),
        status: Set(RoundStatus::Collecting),
        tool_use_ids: Set(json!(["call-x"])),
        purpose: Set(RoundPurpose::Ask),
        baseline_id: Set(None),
        created_at: Set(now),
        submitted_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建轮次");

    ItemActive {
        id: Set(next_id()),
        round_id: Set(round_id),
        project_id: Set(project_id),
        question_key: Set("q1".to_string()),
        sort_order: Set(0),
        question: Set("部署环境？".to_string()),
        options: Set(options.map(|o| json!(o))),
        multi_select: Set(multi_select),
        answer: Set(None),
        answer_text: Set(None),
        status: Set(ItemStatus::Unanswered),
        display_question: Set(Some("软件装在哪？".to_string())),
        display_options: Set(display_options.map(|o| json!(o))),
        display_answer: Set(None),
        answer_source: Set(None),
        created_at: Set(now),
        answered_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建题目");

    (project_id, round_id)
}

async fn submit_answer(
    router: &Router,
    project_id: i64,
    round_id: i64,
    answer: &str,
) -> StatusCode {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/projects/{project_id}/questionnaires/{round_id}/submit"
                ))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "answers": [{"questionKey": "q1", "answer": answer}] }).to_string(),
                ))
                .expect("请求"),
        )
        .await
        .expect("响应");
    let status = resp.status();
    if status != StatusCode::ACCEPTED {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("体");
        panic!(
            "提交应 202，实际 {status}: {}",
            String::from_utf8_lossy(&bytes)
        );
    }
    status
}

/// 查回唯一直映射测试题（按项目隔离，互不干扰）
async fn item_of(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
) -> crate::shared::models::questionnaire_item::Model {
    ItemEntity::find()
        .filter(ItemColumn::ProjectId.eq(project_id))
        .one(db)
        .await
        .expect("查题目")
        .expect("题目存在")
}

/// display[i] 命中且 i 落在原版范围 → 落原版 options[i]（专业答案）
#[tokio::test]
async fn selection_answer_maps_to_original_option() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(
        &db,
        Some(vec!["私有化部署", "SaaS"]),
        Some(vec!["装在自己服务器上", "直接用云上版本", "你帮我定"]),
        false,
    )
    .await;
    let router = app(db.clone());

    submit_answer(&router, project_id, round_id, "直接用云上版本").await;
    let item = item_of(&db, project_id).await;
    assert_eq!(item.answer.as_deref(), Some("SaaS"), "下标直映射回原版选项");
    assert_eq!(item.status, ItemStatus::Answered);
}

/// 逃生选项命中（下标超出原版范围）→ 原话透传给主 Agent
#[tokio::test]
async fn escape_option_passes_through_verbatim() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(
        &db,
        Some(vec!["私有化部署", "SaaS"]),
        Some(vec!["装在自己服务器上", "直接用云上版本", "你帮我定"]),
        false,
    )
    .await;
    let router = app(db.clone());

    submit_answer(&router, project_id, round_id, "你帮我定").await;
    let item = item_of(&db, project_id).await;
    assert_eq!(item.answer.as_deref(), Some("你帮我定"), "逃生选项透传");
    assert_eq!(item.display_answer.as_deref(), Some("你帮我定"));
}

/// 自由输入未命中 → 原样透传
#[tokio::test]
async fn free_text_passes_through_verbatim() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(
        &db,
        Some(vec!["私有化部署", "SaaS"]),
        Some(vec!["装在自己服务器上", "直接用云上版本", "你帮我定"]),
        false,
    )
    .await;
    let router = app(db.clone());

    submit_answer(&router, project_id, round_id, "我们内部已有一套系统").await;
    let item = item_of(&db, project_id).await;
    assert_eq!(
        item.answer.as_deref(),
        Some("我们内部已有一套系统"),
        "未命中片段透传"
    );
}

/// 多选：选项片段 + 自由输入片段混合，逐片段映射后按「、」重组
#[tokio::test]
async fn multiselect_mixed_parts_mapped_and_joined() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(
        &db,
        Some(vec!["库存盘点", "批次追溯"]),
        Some(vec![
            "要知道每种货还剩多少",
            "能查到每批货的去向",
            "你帮我定",
        ]),
        true,
    )
    .await;
    let router = app(db.clone());

    submit_answer(
        &router,
        project_id,
        round_id,
        "要知道每种货还剩多少、还得能导出报表",
    )
    .await;
    let item = item_of(&db, project_id).await;
    assert_eq!(
        item.answer.as_deref(),
        Some("库存盘点、还得能导出报表"),
        "选项片段映射 + 自由片段透传后重组"
    );
}

/// 旧轮次（display_options NULL）→ 原样落库，不映射
#[tokio::test]
async fn legacy_item_without_display_passes_through() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) =
        seed_round(&db, Some(vec!["私有化部署", "SaaS"]), None, false).await;
    let router = app(db.clone());

    submit_answer(&router, project_id, round_id, "装在自己服务器上").await;
    let item = item_of(&db, project_id).await;
    assert_eq!(
        item.answer.as_deref(),
        Some("装在自己服务器上"),
        "旧轮无 display_options → 提交文本原样落 answer"
    );
}

/// display_answer 存用户提交原文（回显真源，与映射后的 answer 列并存）
#[tokio::test]
async fn display_answer_stores_submitted_text() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id) = seed_round(
        &db,
        Some(vec!["每日", "每周"]),
        Some(vec!["每天都盘一次？", "每周盘一次？", "你帮我定"]),
        false,
    )
    .await;
    let router = app(db.clone());

    submit_answer(&router, project_id, round_id, "每周盘一次？").await;
    let item = item_of(&db, project_id).await;
    assert_eq!(item.answer.as_deref(), Some("每周"), "answer 列是专业版");
    assert_eq!(
        item.display_answer.as_deref(),
        Some("每周盘一次？"),
        "display_answer 存用户原文"
    );
}
