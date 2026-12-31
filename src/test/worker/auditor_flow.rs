//! auditor_flow：审计者独立调用 / 解析重试 / 失败降级 / 输入白名单（ADR-015）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::agent::auditor

use std::sync::Arc;

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter};
use serde_json::json;

use crate::agent::auditor::{AuditEntry, AuditOutcome, build_audit_prompt, run_audit};
use crate::shared::audit_domain::{AUDIT_DIMENSIONS, DimensionStatus};
use crate::shared::baseline_domain;
use crate::shared::models::base::next_id;
use crate::shared::models::gap_item::{
    Column as GapColumn, Entity as GapEntity, Model as GapModel,
};
use crate::test::common::{MockProvider, connect_test_db, step_text};
use crate::worker::runner::WorkerDeps;

/// 审计 JSON 文本（markdown fence 包裹；closed_keys 闭合维带证据，其余空白带缺口）
pub(crate) fn audit_text_fenced(closed_keys: &[(&str, Vec<i64>)]) -> String {
    let dims: Vec<serde_json::Value> = AUDIT_DIMENSIONS
        .iter()
        .map(|(k, _, _)| {
            if let Some((_, ids)) = closed_keys.iter().find(|(ck, _)| ck == k) {
                json!({"key": k, "status": "closed", "evidenceIds": ids, "gaps": []})
            } else {
                json!({
                    "key": k, "status": "blank", "evidenceIds": [],
                    "gaps": [{"description": format!("{k} 维度缺口"), "suggestion": format!("请描述 {k}")}]
                })
            }
        })
        .collect();
    let body = json!({"summary": "总评文本", "dimensions": dims}).to_string();
    format!("```json\n{body}\n```")
}

/// 测试 WorkerDeps（MockProvider 走 resolver override，审计与引擎共用同一实例）
async fn deps_with(
    db: &sea_orm::DatabaseConnection,
    mock: MockProvider,
) -> (WorkerDeps, std::path::PathBuf) {
    let ws_root = std::env::temp_dir().join(format!("fde-auditor-{}", next_id()));
    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let llm = crate::test::common::test_resolver(db, Arc::new(mock)).await;
    let deps = WorkerDeps {
        db: db.clone(),
        queue: Arc::new(crate::test::common::MockQueue::new()),
        cfg,
        llm,
    };
    (deps, ws_root)
}

/// 预置 open 基线 + 一条条目，返回条目 id
pub(crate) async fn seed_baseline_with_req(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
) -> i64 {
    let baseline = baseline_domain::ensure_initial_baseline(db, project_id)
        .await
        .expect("基线 #1");
    let now = crate::shared::models::base::now_millis();
    let rid = next_id();
    crate::shared::models::requirement::ActiveModel {
        id: sea_orm::Set(rid),
        project_id: sea_orm::Set(project_id),
        title: sea_orm::Set("库存盘点".to_string()),
        story: sea_orm::Set("作为仓库管理员，想要盘点库存，以便月底对账".to_string()),
        acceptance_criteria: sea_orm::Set(json!(["Given 有库存 When 盘点 Then 生成报告"])),
        status: sea_orm::Set(crate::shared::models::requirement::RequirementStatus::Drafted),
        version: sea_orm::Set(1),
        baseline_id: sea_orm::Set(baseline.id),
        origin_id: sea_orm::Set(rid),
        deleted_at: sea_orm::Set(None),
        created_at: sea_orm::Set(now),
        updated_at: sea_orm::Set(now),
    }
    .insert(db)
    .await
    .expect("插条目");
    rid
}

/// 独立调用落库：fence 容忍 + closed 维计数 + 缺口落登记表
#[tokio::test]
async fn run_audit_records_via_mock_provider() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let r1 = seed_baseline_with_req(&db, project_id).await;
    let (deps, ws_root) = deps_with(
        &db,
        MockProvider::new(vec![step_text(&audit_text_fenced(&[(
            "role_goal",
            vec![r1],
        )]))]),
    )
    .await;

    let outcome = run_audit(&deps.db, &deps.llm, project_id, 1, 1, 1)
        .await
        .expect("审计应成功");
    let (audit_id, closed_count, gap_count) = match outcome {
        AuditOutcome::Recorded {
            audit_id,
            gate,
            closed_count,
            gap_count,
        } => {
            assert!(matches!(
                gate,
                crate::shared::audit_domain::GateStatus::OpenGaps { .. }
            ));
            (audit_id, closed_count, gap_count)
        }
        other => panic!("应 Recorded: {other:?}"),
    };
    assert_eq!(closed_count, 1, "role_goal 闭合");
    assert_eq!(gap_count, 6, "其余六维各产出一个缺口");

    let audit = crate::shared::models::completeness_audit::Entity::find_by_id(audit_id)
        .one(&*db)
        .await
        .expect("查审计")
        .expect("审计行存在");
    assert_eq!(audit.status, "active");
    let gaps = GapEntity::find()
        .filter(GapColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查缺口");
    assert_eq!(gaps.len(), 6);
    assert_eq!(gaps[0].audit_id, audit_id, "缺口溯源挂本次审计");

    std::fs::remove_dir_all(&ws_root).ok();
}

/// 解析失败反馈重试一轮后成功（calls == 2）
#[tokio::test]
async fn audit_retries_once_after_parse_failure() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let r1 = seed_baseline_with_req(&db, project_id).await;
    let mock = MockProvider::new(vec![
        step_text("抱歉，我不知道该输出什么。"), // 无 JSON 对象
        step_text(&audit_text_fenced(&[("role_goal", vec![r1])])),
    ]);
    let (deps, ws_root) = deps_with(&db, mock).await;

    let outcome = run_audit(&deps.db, &deps.llm, project_id, 1, 1, 1)
        .await
        .expect("重试后应成功");
    assert!(matches!(outcome, AuditOutcome::Recorded { .. }));

    std::fs::remove_dir_all(&ws_root).ok();
}

/// 两次解析失败 → Err，不落任何审计记录
#[tokio::test]
async fn audit_fails_after_two_parse_failures() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    seed_baseline_with_req(&db, project_id).await;
    let (deps, ws_root) = deps_with(
        &db,
        MockProvider::new(vec![step_text("还是垃圾输出"), step_text("依旧垃圾输出")]),
    )
    .await;

    let result = run_audit(&deps.db, &deps.llm, project_id, 1, 1, 1).await;
    assert!(result.is_err(), "两次失败应返回 Err");

    let rows = crate::shared::models::completeness_audit::Entity::find()
        .all(&*db)
        .await
        .expect("查审计");
    assert!(rows.is_empty(), "失败不落库");
    std::fs::remove_dir_all(&ws_root).ok();
}

/// 无 open 基线 → Skipped（不算失败）
#[tokio::test]
async fn run_audit_skips_without_open_baseline() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let (deps, ws_root) = deps_with(&db, MockProvider::new(vec![])).await;

    let outcome = run_audit(&deps.db, &deps.llm, project_id, 1, 1, 1)
        .await
        .expect("不报错");
    match outcome {
        AuditOutcome::Skipped { reason } => assert!(reason.contains("无 open 基线"), "{reason}"),
        other => panic!("应 Skipped: {other:?}"),
    }
    std::fs::remove_dir_all(&ws_root).ok();
}

/// 条目为空 → Skipped
#[tokio::test]
async fn run_audit_skips_with_empty_entries() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let (deps, ws_root) = deps_with(&db, MockProvider::new(vec![])).await;

    let outcome = run_audit(&deps.db, &deps.llm, project_id, 1, 1, 1)
        .await
        .expect("不报错");
    match outcome {
        AuditOutcome::Skipped { reason } => assert!(reason.contains("条目为空"), "{reason}"),
        other => panic!("应 Skipped: {other:?}"),
    }
    std::fs::remove_dir_all(&ws_root).ok();
}

/// 输入白名单：closed gaps 注入含 close_note（用户"不做"依据必须可见）；
/// 条目清单含 id/标题/溯源 quote；prompt 无对话历史注入点
#[test]
fn build_audit_prompt_injects_closed_gaps_with_notes() {
    let entries = vec![AuditEntry {
        id: 42,
        title: "库存盘点".to_string(),
        user_story: "作为仓库管理员，想要盘点库存".to_string(),
        acceptance: r#"["Given 有库存 When 盘点 Then 生成报告"]"#.to_string(),
        source_quotes: vec!["我想要月底能对账".to_string()],
    }];
    let closed_gap = GapModel {
        id: 7,
        project_id: 1,
        baseline_id: Some(1),
        audit_id: 3,
        dimension: "integration".to_string(),
        description: "是否对接 ERP".to_string(),
        suggestion: "要不要对接 ERP？".to_string(),
        status: "closed".to_string(),
        close_note: Some("本期不做，用户明示".to_string()),
        created_at: 1000,
        closed_at: Some(2000),
    };
    let prompt = build_audit_prompt(&entries, &[closed_gap]);
    // 条目 + 溯源可见
    assert!(prompt.contains("条目 id 42"), "{prompt}");
    assert!(prompt.contains("我想要月底能对账"), "{prompt}");
    // 合法证据 ID 白名单（ADR-019 决策 1 修订，防证据幻觉）：注入条目 id 清单
    assert!(prompt.contains("合法证据条目 ID 白名单"), "{prompt}");
    assert!(prompt.contains("[42]"), "{prompt}");
    // closed gap 注入含依据原文
    assert!(prompt.contains("本期不做，用户明示"), "{prompt}");
    assert!(prompt.contains("是否对接 ERP"), "{prompt}");
    // 七维 key 白名单 + 输出契约
    assert!(prompt.contains("role_goal"), "{prompt}");
    assert!(prompt.contains("evidenceIds"), "{prompt}");
    // 独立性：无对话历史/问卷内容注入点
    assert!(!prompt.contains("chat_messages"), "{prompt}");
}

/// DimensionStatus 引用防死码（编译期确认 re-export 可用）
#[test]
fn dimension_status_str_mapping() {
    assert_eq!(DimensionStatus::Closed.as_str(), "closed");
}
