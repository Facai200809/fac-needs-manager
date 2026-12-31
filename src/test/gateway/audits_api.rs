//! audits_api：审计列表/详情/窗口②驳回闭合（ADR-014 窗口②，009）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: gateway::api::audits + shared::audit_domain（gate 联动）

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::audit_domain::{self, DimensionAudit, DimensionStatus, GapDraft, GateStatus};
use crate::shared::baseline_domain;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::models::requirement::{ActiveModel as ReqActive, RequirementStatus};
use crate::shared::queue::JobQueue;
use crate::test::common::{MockQueue, connect_test_db};

fn app(db: sea_orm::DatabaseConnection) -> Router {
    build_router(AppState {
        db,
        queue: Arc::new(MockQueue::new()) as Arc<dyn JobQueue>,
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-audits-{}", std::process::id())),
        ),
    })
}

async fn seed_project(db: &sea_orm::DatabaseConnection, project_id: i64) {
    let now = now_millis();
    ProjActive {
        id: Set(project_id),
        name: Set("审计接口测试".to_string()),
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
}

/// 种一条未删条目（审计证据 id 真实性校验要求）
async fn seed_req(db: &sea_orm::DatabaseConnection, project_id: i64, baseline_id: i64) -> i64 {
    let now = now_millis();
    let id = next_id();
    ReqActive {
        id: Set(id),
        project_id: Set(project_id),
        title: Set("库存盘点".to_string()),
        story: Set("作为仓库管理员，想要盘点库存，以便月底对账".to_string()),
        acceptance_criteria: Set(json!(["Given 有库存 When 盘点 Then 生成报告"])),
        status: Set(RequirementStatus::Confirmed),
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

/// 七维全 closed（证据 = 传入条目），identity 维可选带缺口
fn seven_closed_with_gap(evidence: Vec<i64>, gap: Option<(&str, &str)>) -> Vec<DimensionAudit> {
    audit_domain::AUDIT_DIMENSIONS
        .iter()
        .map(|(k, _, _)| DimensionAudit {
            key: k,
            status: DimensionStatus::Closed,
            evidence_ids: evidence.clone(),
            gaps: if *k == "identity" {
                gap.map(|(d, s)| {
                    vec![GapDraft {
                        description: d.to_string(),
                        suggestion: s.to_string(),
                    }]
                })
                .unwrap_or_default()
            } else {
                vec![]
            },
        })
        .collect()
}

async fn get(router: &Router, uri: &str) -> (StatusCode, Value) {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("响应体");
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

async fn post_close(
    router: &Router,
    project_id: i64,
    gap_id: i64,
    note: &str,
) -> (StatusCode, Value) {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/projects/{project_id}/gaps/{gap_id}/close"))
                .header("content-type", "application/json")
                .body(Body::from(json!({ "note": note }).to_string()))
                .expect("请求"),
        )
        .await
        .expect("响应");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("响应体");
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

/// 三接口正常路径：列表含 replaced 历史且倒序；详情带维度中文名映射与缺口行数据
#[tokio::test]
async fn audits_list_and_detail_shape() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    seed_project(&db, project_id).await;
    let baseline_id = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1")
        .id;
    let r1 = seed_req(&db, project_id, baseline_id).await;

    // 审计 1：全 closed 但 identity 带缺口
    let a1 = audit_domain::record_audit(
        &db,
        project_id,
        Some(baseline_id),
        1,
        1,
        1,
        &seven_closed_with_gap(vec![r1], Some(("缺账号体系", "要不要登录？"))),
        "首轮总评",
    )
    .await
    .expect("审计 1");
    // 审计 2：不再报缺口 → 旧缺口闭合、审计 1 置 replaced
    let a2 = audit_domain::record_audit(
        &db,
        project_id,
        Some(baseline_id),
        1,
        2,
        1,
        &seven_closed_with_gap(vec![r1], None),
        "收敛完成",
    )
    .await
    .expect("审计 2");

    let router = app(db.clone());
    let base = format!("/api/projects/{project_id}");

    // 列表：含 replaced 历史，created_at 降序（a2 在前）
    let (status, body) = get(&router, &format!("{base}/audits")).await;
    assert_eq!(status, StatusCode::OK, "200：{body}");
    let list = body.as_array().expect("列表数组");
    assert_eq!(list.len(), 2, "含 replaced 历史");
    assert_eq!(list[0]["id"], json!(a2), "倒序：最新在前");
    assert_eq!(list[1]["id"], json!(a1));
    assert_eq!(list[0]["status"], "active");
    assert_eq!(list[1]["status"], "replaced");
    assert_eq!(list[0]["closedCount"], 7);
    assert_eq!(list[0]["baselineId"], json!(baseline_id));

    // 详情 a1：维度中文名映射 + 缺口行数据（id/status/closeNote 来自 gap_items 行）
    let (status, body) = get(&router, &format!("{base}/audits/{a1}")).await;
    assert_eq!(status, StatusCode::OK, "详情：{body}");
    let dims = body["dimensions"].as_array().expect("七维数组");
    assert_eq!(dims.len(), 7);
    let identity = dims
        .iter()
        .find(|d| d["key"] == "identity")
        .expect("identity 维");
    assert_eq!(identity["name"], "身份权限", "维度名服务端映射");
    assert_eq!(identity["status"], "closed");
    assert_eq!(identity["evidenceIds"], json!([r1]), "证据 id");
    let gaps = identity["gaps"].as_array().expect("缺口数组");
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0]["description"], "缺账号体系");
    assert_eq!(
        gaps[0]["status"], "closed",
        "缺口行生命周期数据（审计 2 已闭合）"
    );
    assert_eq!(gaps[0]["closeNote"], "后续审计闭合");

    // 详情跨项目不可见 → 404
    let other = next_id();
    seed_project(&db, other).await;
    let (status, _) = get(&router, &format!("/api/projects/{other}/audits/{a1}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "跨项目 404");
}

/// 窗口②驳回闭合：note 必填非空 / 跨项目 404 / close 成功 / 幂等不覆写依据 / gate 联动转 AllClosed
#[tokio::test]
async fn gap_close_requires_note_and_unblocks_gate() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    seed_project(&db, project_id).await;
    let baseline_id = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1")
        .id;
    let r1 = seed_req(&db, project_id, baseline_id).await;
    audit_domain::record_audit(
        &db,
        project_id,
        Some(baseline_id),
        1,
        1,
        1,
        &seven_closed_with_gap(vec![r1], Some(("缺账号体系", "要不要登录？"))),
        "",
    )
    .await
    .expect("种带缺口审计");
    let gap = crate::shared::models::gap_item::Entity::find()
        .filter(crate::shared::models::gap_item::Column::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查缺口")
        .expect("缺口行");

    let router = app(db.clone());

    // 空 note → 400（驳回必须带依据）
    let (status, body) = post_close(&router, project_id, gap.id, "   ").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "空 note 应 400：{body}");

    // 跨项目 404
    let other = next_id();
    seed_project(&db, other).await;
    let (status, _) = post_close(&router, other, gap.id, "别的项目看不见").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "跨项目缺口 404");

    // 带依据闭合 → 200，缺口 closed + note 原文
    let (status, body) = post_close(&router, project_id, gap.id, "本期不做，已与客户确认").await;
    assert_eq!(status, StatusCode::OK, "close 应成功：{body}");
    assert_eq!(body["status"], "closed");
    assert_eq!(body["closeNote"], "本期不做，已与客户确认");

    // 幂等：重复 close → 200 且不覆写既有依据
    let (status, body) = post_close(&router, project_id, gap.id, "第二次提交").await;
    assert_eq!(status, StatusCode::OK, "幂等 200：{body}");
    assert_eq!(
        body["closeNote"], "本期不做，已与客户确认",
        "不覆写依据原文"
    );

    // gate 联动：缺口闭合后 gate_status 转 AllClosed（下次定稿判定生效）
    match audit_domain::gate_status(&*db, project_id, baseline_id)
        .await
        .expect("gate")
    {
        GateStatus::AllClosed { .. } => {}
        other => panic!("close 后应 AllClosed: {other:?}"),
    }
}
