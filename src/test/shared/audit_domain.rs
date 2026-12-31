//! audit_domain：证据规则解析 / 落库对账 / gate / digest（ADR-015）
//! （FDE_TEST_DATABASE_URL 活体库，parse 纯逻辑用例除外）
//!
//! 覆盖目标: src::shared::audit_domain

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::shared::audit_domain::{
    self, AuditError, DimensionAudit, DimensionStatus, GapDraft, GateStatus, audit_digest,
    gate_status, parse_audit_json, record_audit,
};
use crate::shared::baseline_domain;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::completeness_audit::{
    Column as AuditColumn, Entity as AuditEntity, STATUS_ACTIVE, STATUS_REPLACED,
};
use crate::shared::models::gap_item::{
    ActiveModel as GapActive, Column as GapColumn, Entity as GapEntity,
};
use crate::shared::models::requirement::{ActiveModel as ReqActive, RequirementStatus};
use crate::test::common::connect_test_db;

/// 空白维（无缺口）
fn blank(key: &'static str) -> DimensionAudit {
    DimensionAudit {
        key,
        status: DimensionStatus::Blank,
        evidence_ids: vec![],
        gaps: vec![],
    }
}

/// 闭合维
fn closed(key: &'static str, evidence: Vec<i64>) -> DimensionAudit {
    DimensionAudit {
        key,
        status: DimensionStatus::Closed,
        evidence_ids: evidence,
        gaps: vec![],
    }
}

/// 带单缺口的空白维
fn blank_with_gap(key: &'static str, desc: &str, sug: &str) -> DimensionAudit {
    DimensionAudit {
        key,
        status: DimensionStatus::Blank,
        evidence_ids: vec![],
        gaps: vec![GapDraft {
            description: desc.to_string(),
            suggestion: sug.to_string(),
        }],
    }
}

/// 七维全集构造：按 key 打补丁，缺省空白
fn seven(mut patch: impl FnMut(&'static str) -> Option<DimensionAudit>) -> Vec<DimensionAudit> {
    audit_domain::AUDIT_DIMENSIONS
        .iter()
        .map(|(k, _, _)| patch(k).unwrap_or_else(|| blank(k)))
        .collect()
}

/// 插入一条未删条目（挂指定基线；origin_id = 自身 id 链首语义）
async fn seed_req(db: &sea_orm::DatabaseConnection, project_id: i64, baseline_id: i64) -> i64 {
    let now = now_millis();
    let id = next_id();
    ReqActive {
        id: Set(id),
        project_id: Set(project_id),
        title: Set("库存盘点".to_string()),
        story: Set("作为仓库管理员，想要盘点库存，以便月底对账".to_string()),
        acceptance_criteria: Set(json!(["Given 有库存 When 盘点 Then 生成报告"])),
        status: Set(RequirementStatus::Drafted),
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

// ─── parse 纯逻辑用例 ───────────────────────────────────────────

/// 合法七维 JSON 解析通过
#[test]
fn parse_accepts_well_formed_seven_dimensions() {
    let raw = json!({
        "summary": "总评",
        "dimensions": [
            {"key": "role_goal", "status": "closed", "evidenceIds": [1, 2], "gaps": []},
            {"key": "process_loop", "status": "partial", "evidenceIds": [], "gaps": [{"description": "缺退货流程", "suggestion": "问退货"}]},
            {"key": "data", "status": "blank", "gaps": []},
            {"key": "identity", "status": "blank", "gaps": []},
            {"key": "integration", "status": "blank", "gaps": []},
            {"key": "ops_basics", "status": "blank", "gaps": []},
            {"key": "nfr_release", "status": "blank", "gaps": []}
        ]
    });
    let dims = parse_audit_json(&raw).expect("应解析通过");
    assert_eq!(dims.len(), 7);
    assert_eq!(dims[0].status, DimensionStatus::Closed);
    assert_eq!(dims[0].evidence_ids, vec![1, 2]);
    assert_eq!(dims[1].status, DimensionStatus::Partial);
    assert_eq!(dims[1].gaps.len(), 1);
}

/// closed 且 evidenceIds 为空 → 强制降级 Partial（防印象打勾）
#[test]
fn parse_downgrades_closed_without_evidence_to_partial() {
    let raw = json!({
        "dimensions": [
            {"key": "role_goal", "status": "closed", "evidenceIds": []},
            {"key": "process_loop", "status": "blank"},
            {"key": "data", "status": "blank"},
            {"key": "identity", "status": "blank"},
            {"key": "integration", "status": "blank"},
            {"key": "ops_basics", "status": "blank"},
            {"key": "nfr_release", "status": "blank"}
        ]
    });
    let dims = parse_audit_json(&raw).expect("应解析通过");
    assert_eq!(dims[0].status, DimensionStatus::Partial);
}

/// 维度 key 不在白名单 → UnknownDimension
#[test]
fn parse_rejects_unknown_dimension_key() {
    let raw = json!({
        "dimensions": [
            {"key": "role_goal", "status": "closed", "evidenceIds": [1]},
            {"key": "made_up", "status": "blank"},
            {"key": "data", "status": "blank"},
            {"key": "identity", "status": "blank"},
            {"key": "integration", "status": "blank"},
            {"key": "ops_basics", "status": "blank"},
            {"key": "nfr_release", "status": "blank"}
        ]
    });
    match parse_audit_json(&raw) {
        Err(AuditError::UnknownDimension(k)) => assert_eq!(k, "made_up"),
        other => panic!("应报 UnknownDimension: {other:?}"),
    }
}

/// status 不在白名单 → BadStatus
#[test]
fn parse_rejects_bad_status() {
    let raw = json!({
        "dimensions": [
            {"key": "role_goal", "status": "great"},
            {"key": "process_loop", "status": "blank"},
            {"key": "data", "status": "blank"},
            {"key": "identity", "status": "blank"},
            {"key": "integration", "status": "blank"},
            {"key": "ops_basics", "status": "blank"},
            {"key": "nfr_release", "status": "blank"}
        ]
    });
    match parse_audit_json(&raw) {
        Err(AuditError::BadStatus(k, s)) => {
            assert_eq!(k, "role_goal");
            assert_eq!(s, "great");
        }
        other => panic!("应报 BadStatus: {other:?}"),
    }
}

/// gaps 项缺 description / 非对象 → Parse（畸形缺口不静默丢弃，反馈重试）
#[test]
fn parse_rejects_malformed_gap_items() {
    // 缺 description
    let raw = json!({
        "dimensions": [
            {"key": "role_goal", "status": "blank", "gaps": [{"suggestion": "只有建议"}]},
            {"key": "process_loop", "status": "blank"},
            {"key": "data", "status": "blank"},
            {"key": "identity", "status": "blank"},
            {"key": "integration", "status": "blank"},
            {"key": "ops_basics", "status": "blank"},
            {"key": "nfr_release", "status": "blank"}
        ]
    });
    match parse_audit_json(&raw) {
        Err(AuditError::Parse(msg)) => assert!(msg.contains("description"), "{msg}"),
        other => panic!("应报 Parse: {other:?}"),
    }

    // gaps 项为非对象
    let raw2 = json!({
        "dimensions": [
            {"key": "role_goal", "status": "blank", "gaps": ["垃圾"]},
            {"key": "process_loop", "status": "blank"},
            {"key": "data", "status": "blank"},
            {"key": "identity", "status": "blank"},
            {"key": "integration", "status": "blank"},
            {"key": "ops_basics", "status": "blank"},
            {"key": "nfr_release", "status": "blank"}
        ]
    });
    match parse_audit_json(&raw2) {
        Err(AuditError::Parse(msg)) => assert!(msg.contains("gaps 项"), "{msg}"),
        other => panic!("应报 Parse: {other:?}"),
    }
}

/// 维度数 ≠ 7 / key 集不全 → Parse（禁止跳维）
#[test]
fn parse_rejects_missing_or_duplicate_dimensions() {
    // 缺一维（6 个）
    let raw = json!({"dimensions": [
        {"key": "role_goal", "status": "blank"},
        {"key": "process_loop", "status": "blank"},
        {"key": "data", "status": "blank"},
        {"key": "identity", "status": "blank"},
        {"key": "integration", "status": "blank"},
        {"key": "ops_basics", "status": "blank"}
    ]});
    assert!(matches!(parse_audit_json(&raw), Err(AuditError::Parse(_))));

    // 重复 + 缺失（7 个但 key 集不全）
    let raw2 = json!({"dimensions": [
        {"key": "role_goal", "status": "blank"},
        {"key": "role_goal", "status": "blank"},
        {"key": "data", "status": "blank"},
        {"key": "identity", "status": "blank"},
        {"key": "integration", "status": "blank"},
        {"key": "ops_basics", "status": "blank"},
        {"key": "nfr_release", "status": "blank"}
    ]});
    assert!(matches!(parse_audit_json(&raw2), Err(AuditError::Parse(_))));
}

/// 非 JSON 顶层 → Parse
#[test]
fn parse_rejects_non_object_input() {
    assert!(matches!(
        parse_audit_json(&json!("垃圾")),
        Err(AuditError::Parse(_))
    ));
}

// ─── 落库 + 对账（DB） ─────────────────────────────────────────

/// 对账三态 + replaced 链：新增缺口 insert open / 维度闭合 → closed("后续审计闭合")
/// / 同缺口保持不动（不重置 asking）；旧审计置 replaced 保留行
#[tokio::test]
async fn record_audit_replaces_and_reconciles_gaps() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let r1 = seed_req(&db, project_id, baseline.id).await;
    let r2 = seed_req(&db, project_id, baseline.id).await;

    // 审计 1：role_goal 闭合；process_loop 空白带缺口
    let dims1 = seven(|k| match k {
        "role_goal" => Some(closed(k, vec![r1])),
        "process_loop" => Some(blank_with_gap(k, "缺订单流程", "订单从哪来到哪去？")),
        _ => None,
    });
    let a1 = record_audit(
        &db,
        project_id,
        Some(baseline.id),
        1,
        1,
        1,
        &dims1,
        "首轮总评",
    )
    .await
    .expect("审计 1 落库");
    let gaps = GapEntity::find()
        .filter(GapColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查缺口");
    assert_eq!(gaps.len(), 1, "新缺口应 insert open");
    assert_eq!(gaps[0].dimension, "process_loop");
    assert_eq!(gaps[0].status, "open");
    let a1_row = AuditEntity::find_by_id(a1)
        .one(&*db)
        .await
        .expect("查审计 1")
        .expect("审计 1 行");
    assert_eq!(a1_row.status, STATUS_ACTIVE);
    assert_eq!(a1_row.closed_count, 1);
    assert_eq!(a1_row.summary.as_deref(), Some("首轮总评"));

    // 审计 2：process_loop 转闭合（旧缺口闭合）+ data 出新缺口
    let dims2 = seven(|k| match k {
        "role_goal" => Some(closed(k, vec![r1])),
        "process_loop" => Some(closed(k, vec![r2])),
        "data" => Some(blank_with_gap(k, "缺数据保留策略", "数据保留多久？")),
        _ => None,
    });
    let _a2 = record_audit(&db, project_id, Some(baseline.id), 1, 2, 1, &dims2, "")
        .await
        .expect("审计 2 落库");

    // 审计 1 置 replaced 保留行（溯源资产）；active 唯一
    let a1_after = AuditEntity::find_by_id(a1)
        .one(&*db)
        .await
        .expect("查审计 1")
        .expect("审计 1 行");
    assert_eq!(
        a1_after.status, STATUS_REPLACED,
        "旧审计应置 replaced 且保留"
    );
    let active = AuditEntity::find()
        .filter(AuditColumn::ProjectId.eq(project_id))
        .filter(AuditColumn::Status.eq(STATUS_ACTIVE))
        .all(&*db)
        .await
        .expect("查 active");
    assert_eq!(active.len(), 1);

    // 对账：process_loop 缺口闭合 note="后续审计闭合"；data 新缺口 open
    let mut gaps = GapEntity::find()
        .filter(GapColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查缺口");
    gaps.sort_by_key(|g| g.created_at);
    assert_eq!(gaps.len(), 2, "闭合行保留 + 新增一条");
    let closed_gap = gaps
        .iter()
        .find(|g| g.dimension == "process_loop")
        .expect("旧缺口行");
    assert_eq!(closed_gap.status, "closed");
    assert_eq!(closed_gap.close_note.as_deref(), Some("后续审计闭合"));
    assert!(closed_gap.closed_at.is_some());
    let new_gap = gaps
        .iter()
        .find(|g| g.dimension == "data")
        .expect("新缺口行");
    assert_eq!(new_gap.status, "open");

    // 对账"保持"：data 缺口置 asking 后，审计 3 仍报同缺口 → 不重置、不重复
    let asking = GapActive {
        id: Set(new_gap.id),
        status: Set("asking".to_string()),
        ..Default::default()
    };
    asking.update(&*db).await.expect("置 asking");
    let _a3 = record_audit(&db, project_id, Some(baseline.id), 1, 3, 1, &dims2, "")
        .await
        .expect("审计 3 落库");
    let data_gaps = GapEntity::find()
        .filter(GapColumn::ProjectId.eq(project_id))
        .filter(GapColumn::Dimension.eq("data"))
        .all(&*db)
        .await
        .expect("查 data 缺口");
    assert_eq!(data_gaps.len(), 1, "同缺口不重复插入");
    assert_eq!(data_gaps[0].status, "asking", "答案在途不重置");
}

/// 证据校验：evidence_ids 不在 requirements 表 → 拒绝整份审计（无落库）
#[tokio::test]
async fn record_audit_rejects_fabricated_evidence_ids() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    seed_req(&db, project_id, baseline.id).await;

    let dims = seven(|k| match k {
        "role_goal" => Some(closed(k, vec![999_999_999])), // 编造 id
        _ => None,
    });
    let result = record_audit(&db, project_id, Some(baseline.id), 1, 1, 1, &dims, "").await;
    match result {
        Err(AuditError::Parse(msg)) => assert!(msg.contains("证据条目 ID"), "{msg}"),
        other => panic!("应拒绝整份审计: {other:?}"),
    }
    let rows = AuditEntity::find()
        .filter(AuditColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查审计");
    assert!(rows.is_empty(), "拒绝后不应有任何落库");
}

// ─── gate 三态 ─────────────────────────────────────────────────

/// NoAudit / OpenGaps / AllClosed 三态
#[tokio::test]
async fn gate_status_covers_three_states() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let r1 = seed_req(&db, project_id, baseline.id).await;

    // 1. 无审计 → NoAudit
    assert!(matches!(
        gate_status(&*db, project_id, baseline.id)
            .await
            .expect("gate"),
        GateStatus::NoAudit
    ));

    // 2. 有审计带缺口 → OpenGaps
    let dims = seven(|k| match k {
        "role_goal" => Some(closed(k, vec![r1])),
        "identity" => Some(blank_with_gap(k, "缺账号体系", "要不要登录？")),
        _ => None,
    });
    record_audit(&db, project_id, Some(baseline.id), 1, 1, 1, &dims, "")
        .await
        .expect("落库");
    match gate_status(&*db, project_id, baseline.id)
        .await
        .expect("gate")
    {
        GateStatus::OpenGaps { gaps, .. } => assert_eq!(gaps.len(), 1),
        other => panic!("应 OpenGaps: {other:?}"),
    }

    // 3. 七维全闭合且无缺口 → AllClosed
    let dims_all = seven(|k| Some(closed(k, vec![r1])));
    record_audit(&db, project_id, Some(baseline.id), 1, 2, 1, &dims_all, "")
        .await
        .expect("落库");
    match gate_status(&*db, project_id, baseline.id)
        .await
        .expect("gate")
    {
        GateStatus::AllClosed { .. } => {}
        other => panic!("应 AllClosed: {other:?}"),
    }
}

// ─── digest ────────────────────────────────────────────────────

/// digest：无审计 → None；有审计 → 含维度名/缺口描述/闭合数的稳定格式
#[tokio::test]
async fn audit_digest_format_is_stable() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let r1 = seed_req(&db, project_id, baseline.id).await;

    assert!(
        audit_digest(&db, project_id)
            .await
            .expect("digest")
            .is_none()
    );

    let dims = seven(|k| match k {
        "role_goal" => Some(closed(k, vec![r1])),
        "identity" => Some(blank_with_gap(k, "缺账号体系", "要不要登录？")),
        _ => None,
    });
    record_audit(
        &db,
        project_id,
        Some(baseline.id),
        1,
        1,
        1,
        &dims,
        "首轮总评",
    )
    .await
    .expect("落库");
    let text = audit_digest(&db, project_id)
        .await
        .expect("digest")
        .expect("有审计应非空");
    assert!(text.contains("1/7 维闭合"), "{text}");
    // 七维名与 AUDIT_DIMENSIONS 字面一致
    assert!(text.contains("角色与目标"), "{text}");
    assert!(text.contains("身份权限"), "{text}");
    assert!(text.contains("缺账号体系"), "{text}");
    assert!(text.contains("未闭合缺口"), "{text}");
    assert!(text.contains("总评：首轮总评"), "{text}");
}
