//! baseline_seal_flow：定稿确认链路（出卷 purpose/baseline_id → submit 受理 →
//! 闭合收口由 baseline_seal 工具内联执行，提交路径不再判 seal）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: worker::questionnaire（定稿卷落库）+ gateway::api::questionnaire（submit 受理）
//! + shared::baseline_domain（seal 事务由工具测试覆盖）

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::baseline_domain;
use crate::shared::models::agent_run::ActiveModel as RunActive;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::baseline::{BaselineStatus, Entity as BaselineEntity};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::models::questionnaire_item::{ActiveModel as ItemActive, ItemStatus};
use crate::shared::models::questionnaire_round::{
    ActiveModel as RoundActive, Column as RoundColumn, Entity as RoundEntity, RoundPurpose,
    RoundStatus,
};
use crate::shared::models::requirement::{ActiveModel as ReqActive, RequirementStatus};
use crate::shared::queue::JobQueue;
use crate::test::common::{MockQueue, connect_test_db};
use crate::worker::questionnaire::{
    QuestionDraft, SuspendContext, SuspendSnapshot, ensure_rounds_on_suspend,
};

fn app(db: sea_orm::DatabaseConnection, queue: Arc<dyn JobQueue>) -> Router {
    build_router(AppState {
        db,
        queue,
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-seal-{}", std::process::id())),
        ),
    })
}

/// 插入指定状态的需求条目（挂指定基线，物化模型 seal scope = open 基线条目集）
async fn seed_req(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    baseline_id: i64,
    status: crate::shared::models::requirement::RequirementStatus,
) -> i64 {
    let now = now_millis();
    let id = next_id();
    ReqActive {
        id: Set(id),
        project_id: Set(project_id),
        title: Set("库存盘点".to_string()),
        story: Set("作为仓库管理员，想要盘点库存，以便月底对账".to_string()),
        acceptance_criteria: Set(json!(["Given 有库存 When 盘点 Then 生成报告"])),
        status: Set(status),
        version: Set(1),
        baseline_id: Set(baseline_id),
        origin_id: Set(id),
        deleted_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("插条目")
    .id
}

/// 出定稿确认卷 → round.purpose/baseline_id 正确（worker 落库口径）
#[tokio::test]
async fn seal_round_purpose_and_baseline_id_recorded() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline_id = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1")
        .id;

    let snapshots = vec![SuspendSnapshot {
        tool_use_id: "call-seal".to_string(),
        purpose: RoundPurpose::BaselineSeal,
        questions: vec![QuestionDraft {
            key: "confirm".to_string(),
            text: "确认定稿当前基线？".to_string(),
            options: Some(vec!["确认定稿".to_string(), "暂不定稿".to_string()]),
            multi_select: false,
            display_text: None,
            display_options: None,
        }],
    }];
    ensure_rounds_on_suspend(
        &db,
        SuspendContext {
            project_id,
            run_id: next_id(),
            batch: 3,
            turn: Some(2),
            summary: Some("等待你确认定稿"),
            purpose: RoundPurpose::BaselineSeal,
        },
        &snapshots,
    )
    .await
    .expect("出定稿卷");

    let round = RoundEntity::find()
        .filter(RoundColumn::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查轮次")
        .expect("轮次存在");
    assert_eq!(round.purpose, RoundPurpose::BaselineSeal);
    assert_eq!(round.baseline_id, Some(baseline_id), "定稿卷落活跃基线 id");

    // 常规提问卷不落 baseline_id
    let ask_snaps = vec![SuspendSnapshot {
        tool_use_id: "call-ask".to_string(),
        purpose: RoundPurpose::Ask,
        questions: vec![QuestionDraft {
            key: "q".to_string(),
            text: "普通问题".to_string(),
            options: None,
            multi_select: false,
            display_text: None,
            display_options: None,
        }],
    }];
    ensure_rounds_on_suspend(
        &db,
        SuspendContext {
            project_id,
            run_id: next_id(),
            batch: 4,
            turn: None,
            summary: None,
            purpose: RoundPurpose::Ask,
        },
        &ask_snaps,
    )
    .await
    .expect("出普通卷");
    let ask_round = RoundEntity::find()
        .filter(RoundColumn::ProjectId.eq(project_id))
        .filter(RoundColumn::Purpose.eq(RoundPurpose::Ask))
        .one(&*db)
        .await
        .expect("查轮次")
        .expect("轮次存在");
    assert_eq!(ask_round.baseline_id, None, "普通卷不落基线");
}

/// 预置：项目 + open 基线 + waiting run + 定稿确认卷（collecting）+ 指定状态的条目
async fn seed_seal_round(db: &sea_orm::DatabaseConnection, confirmed: bool) -> (i64, i64, i64) {
    let now = now_millis();
    let project_id = next_id();
    ProjActive {
        id: Set(project_id),
        name: Set("定稿链路测试".to_string()),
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
    let baseline_id = baseline_domain::ensure_initial_baseline(db, project_id)
        .await
        .expect("基线 #1")
        .id;
    seed_req(
        db,
        project_id,
        baseline_id,
        if confirmed {
            RequirementStatus::Confirmed
        } else {
            RequirementStatus::Drafted
        },
    )
    .await;

    let run_id = next_id();
    RunActive {
        id: Set(run_id),
        project_id: Set(project_id),
        status: Set("waiting".to_string()),
        batch: Set(2),
        turn: Set(1),
        total_turns: Set(24),
        cost_cny: Set(0.01),
        state: Set(Some(json!({"suspendedCalls": [
            {"toolUseId": "call-seal", "toolName": "ask_user", "args": {"purpose": "baseline_seal", "questions": [
                {"question_id": "confirm", "text": "确认定稿？", "options": ["确认定稿"]}]}}
        ]}))),
        summary: Set(None),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("建 waiting run");

    let round_id = next_id();
    RoundActive {
        id: Set(round_id),
        project_id: Set(project_id),
        run_id: Set(run_id),
        batch: Set(2),
        turn: Set(Some(1)),
        summary: Set(None),
        status: Set(RoundStatus::Collecting),
        tool_use_ids: Set(json!(["call-seal"])),
        purpose: Set(RoundPurpose::BaselineSeal),
        baseline_id: Set(Some(baseline_id)),
        created_at: Set(now),
        submitted_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建定稿卷");
    ItemActive {
        id: Set(next_id()),
        round_id: Set(round_id),
        project_id: Set(project_id),
        question_key: Set("confirm".to_string()),
        sort_order: Set(0),
        question: Set("确认定稿？".to_string()),
        options: Set(Some(json!(["确认定稿"]))),
        multi_select: Set(false),
        answer: Set(None),
        answer_text: Set(None),
        status: Set(ItemStatus::Unanswered),
        display_question: Set(None),
        display_options: Set(None),
        display_answer: Set(None),
        answer_source: Set(None),
        created_at: Set(now),
        answered_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建题目");

    (project_id, round_id, baseline_id)
}

async fn submit(
    router: &Router,
    project_id: i64,
    round_id: i64,
    body: serde_json::Value,
) -> (StatusCode, String) {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/projects/{project_id}/questionnaires/{round_id}/submit"
                ))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("请求"),
        )
        .await
        .expect("响应");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("响应体");
    (status, String::from_utf8_lossy(&bytes).to_string())
}

/// submit 定稿卷 → 202 受理 + round=submitted + 联动 Resume 入队 + 基线仍 open
/// （ADR-015 修订：闭合收口移至 baseline_seal 工具内联审计，提交路径无 seal 判定、
/// 不存在 409 分支；判定对象新鲜性由工具前置的独立审计保证）
#[tokio::test]
async fn submit_seal_round_accepts_and_defers_seal_to_tool() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let (project_id, round_id, baseline_id) = seed_seal_round(&db, true).await;
    let queue = Arc::new(MockQueue::new());
    let router = app(db.clone(), queue.clone());

    let (status, body) = submit(
        &router,
        project_id,
        round_id,
        json!({"answers": [{"questionKey": "confirm", "answer": "确认定稿"}]}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "定稿卷提交应 202 受理：{body}"
    );

    // 答卷本身照常提交（round=submitted，联动入队）
    let round = RoundEntity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查轮次")
        .expect("存在");
    assert_eq!(round.status, RoundStatus::Submitted);
    assert_eq!(queue.claim_all_for_test().len(), 1);
    assert_eq!(queue.claim_all_for_test()[0].1, "resume");

    // 基线仍 open（闭合收口在工具内联审计后执行，提交不触发 seal）
    let b = BaselineEntity::find_by_id(baseline_id)
        .one(&*db)
        .await
        .expect("查基线")
        .expect("存在");
    assert_eq!(b.status, BaselineStatus::Open);
    assert!(
        b.snapshot
            .as_array()
            .map(|a| a.is_empty())
            .unwrap_or(b.snapshot.is_null()),
        "提交阶段不冻结快照"
    );
}
