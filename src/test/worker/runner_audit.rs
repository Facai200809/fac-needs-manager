//! runner_audit：收口跑审计 + digest 注入 + Suspended 不跑（ADR-015）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::worker::runner 收口编排 / build_session 注入

use std::sync::Arc;

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::shared::audit_domain::{AUDIT_DIMENSIONS, audit_digest, record_audit};
use crate::shared::baseline_domain;
use crate::shared::models::agent_run::{Column as RunColumn, Entity as RunEntity};
use crate::shared::models::base::next_id;
use crate::shared::models::completeness_audit::{Column as AuditColumn, Entity as AuditEntity};
use crate::shared::models::requirement::{ActiveModel as ReqActive, RequirementStatus};
use crate::shared::queue::JobQueue;
use crate::test::common::{MockProvider, MockQueue, connect_test_db, step_ask_user, step_text};
use crate::worker::runner::{WorkerDeps, build_session, run_one};

/// 审计 JSON 文本（无 fence；closed_keys 闭合，其余空白带缺口）
fn audit_text(closed_keys: &[(&str, Vec<i64>)]) -> String {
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
    json!({"summary": "总评", "dimensions": dims}).to_string()
}

/// 预置项目 + open 基线 + 一条条目
async fn seed_project_flow(db: &sea_orm::DatabaseConnection, project_id: i64) -> i64 {
    let now = crate::shared::models::base::now_millis();
    crate::shared::models::project::ActiveModel {
        id: Set(project_id),
        name: Set("runner 审计测试".to_string()),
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
    let baseline = baseline_domain::ensure_initial_baseline(db, project_id)
        .await
        .expect("基线 #1");
    let rid = next_id();
    ReqActive {
        id: Set(rid),
        project_id: Set(project_id),
        title: Set("库存盘点".to_string()),
        story: Set("作为仓库管理员，想要盘点库存，以便月底对账".to_string()),
        acceptance_criteria: Set(json!(["Given 有库存 When 盘点 Then 生成报告"])),
        status: Set(RequirementStatus::Drafted),
        version: Set(1),
        baseline_id: Set(baseline.id),
        origin_id: Set(rid),
        deleted_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("插条目");
    rid
}

async fn deps_with(
    db: &sea_orm::DatabaseConnection,
    mock: MockProvider,
    queue: Arc<MockQueue>,
) -> (WorkerDeps, std::path::PathBuf) {
    let ws_root = std::env::temp_dir().join(format!("fde-runner-audit-{}", next_id()));
    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let llm = crate::test::common::test_resolver(db, Arc::new(mock)).await;
    let deps = WorkerDeps {
        db: db.clone(),
        queue,
        cfg,
        llm,
    };
    (deps, ws_root)
}

/// Completed 收口自动跑审计 + 事件产出的落库证据（run/job 照常收口）
#[tokio::test]
async fn completed_run_triggers_audit() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = 993_001;
    let r1 = seed_project_flow(&db, project_id).await;

    let queue = Arc::new(MockQueue::new());
    let job = queue
        .enqueue(crate::shared::queue::NewJob {
            project_id,
            kind: crate::shared::models::agent_run_job::JobKind::Start,
            payload: Some(json!({ "content": "我要进销存", "batch": 1 })),
        })
        .await
        .expect("入队");
    // 第 1 步给引擎收口，第 2 步给审计者
    let (deps, ws_root) = deps_with(
        &db,
        MockProvider::new(vec![
            step_text("好的，需求已整理完成"),
            step_text(&audit_text(&[("role_goal", vec![r1])])),
        ]),
        queue.clone(),
    )
    .await;

    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    // 主链路照常收口：run completed、job completed
    let run = RunEntity::find()
        .filter(RunColumn::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查 run")
        .expect("run 存在");
    assert_eq!(run.status, "completed");
    assert!(queue.completed().contains(&job.id), "job 应标记完成");
    assert!(queue.failed().is_empty(), "审计失败才可能 fail，此处不应有");

    // 审计记录落库（挂本 run）
    let audits = AuditEntity::find()
        .filter(AuditColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查审计");
    assert_eq!(audits.len(), 1, "Completed 应产生一条审计记录");
    assert_eq!(audits[0].run_id, run.id);
    assert_eq!(audits[0].status, "active");
    assert_eq!(audits[0].closed_count, 1);

    std::fs::remove_dir_all(&ws_root).ok();
}

/// 审计失败（两次解析失败）→ run 仍 completed、job 照常 complete、无审计记录
#[tokio::test]
async fn audit_failure_does_not_fail_run() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = 993_002;
    seed_project_flow(&db, project_id).await;

    let queue = Arc::new(MockQueue::new());
    let job = queue
        .enqueue(crate::shared::queue::NewJob {
            project_id,
            kind: crate::shared::models::agent_run_job::JobKind::Start,
            payload: Some(json!({ "content": "我要进销存", "batch": 1 })),
        })
        .await
        .expect("入队");
    let (deps, ws_root) = deps_with(
        &db,
        MockProvider::new(vec![
            step_text("需求已整理完成"),
            step_text("垃圾输出一"),
            step_text("垃圾输出二"),
        ]),
        queue.clone(),
    )
    .await;

    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    let run = RunEntity::find()
        .filter(RunColumn::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查 run")
        .expect("run 存在");
    assert_eq!(run.status, "completed", "审计失败不影响主 run");
    assert!(queue.completed().contains(&job.id), "job 照常 complete");
    assert!(queue.failed().is_empty());
    let audits = AuditEntity::find()
        .filter(AuditColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查审计");
    assert!(audits.is_empty(), "解析两次失败不落审计");

    std::fs::remove_dir_all(&ws_root).ok();
}

/// Suspended 不跑审计（挂起是中间态，条目集未定）
#[tokio::test]
async fn suspended_run_skips_audit() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = 993_003;
    seed_project_flow(&db, project_id).await;

    let queue = Arc::new(MockQueue::new());
    let job = queue
        .enqueue(crate::shared::queue::NewJob {
            project_id,
            kind: crate::shared::models::agent_run_job::JobKind::Start,
            payload: Some(json!({ "content": "帮我做进销存", "batch": 1 })),
        })
        .await
        .expect("入队");
    let (deps, ws_root) =
        deps_with(&db, MockProvider::new(vec![step_ask_user()]), queue.clone()).await;

    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    let run = RunEntity::find()
        .filter(RunColumn::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查 run")
        .expect("run 存在");
    assert_eq!(run.status, "waiting");
    let audits = AuditEntity::find()
        .filter(AuditColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查审计");
    assert!(audits.is_empty(), "Suspended 不产生审计");

    std::fs::remove_dir_all(&ws_root).ok();
}

/// digest 注入：有审计 + open 缺口 → system prompt 含审计概览与缺口描述；无审计不注入
#[tokio::test]
async fn build_session_injects_audit_digest() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = 993_004;
    let r1 = seed_project_flow(&db, project_id).await;
    let queue = Arc::new(MockQueue::new());
    let ws_root = std::env::temp_dir().join(format!("fde-runner-digest-{}", next_id()));
    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let llm = crate::test::common::test_resolver(&db, Arc::new(MockProvider::new(vec![]))).await;
    let deps = WorkerDeps {
        db: db.clone(),
        queue,
        cfg,
        llm,
    };

    // 无审计 → 不注入
    let no_digest = audit_digest(&db, project_id).await.expect("digest");
    assert!(no_digest.is_none());
    let session = build_session(
        &deps,
        project_id,
        crate::shared::interview_domain::MODE_QUESTIONNAIRE,
        1,
        None,
        no_digest,
    );
    assert!(!session.config.system_prompt.contains("当前完整性审计"));

    // 落一条带缺口的审计 → digest 含缺口描述并注入
    let dims: Vec<serde_json::Value> = AUDIT_DIMENSIONS
        .iter()
        .map(|(k, _, _)| {
            if *k == "role_goal" {
                json!({"key": k, "status": "closed", "evidenceIds": [r1], "gaps": []})
            } else if *k == "identity" {
                json!({
                    "key": k, "status": "blank", "evidenceIds": [],
                    "gaps": [{"description": "缺账号体系", "suggestion": "要不要登录？"}]
                })
            } else {
                json!({"key": k, "status": "blank", "evidenceIds": [], "gaps": []})
            }
        })
        .collect();
    let dims: Vec<crate::shared::audit_domain::DimensionAudit> =
        crate::shared::audit_domain::parse_audit_json(&json!({ "dimensions": dims }))
            .expect("解析");
    record_audit(&db, project_id, None, 1, 1, 1, &dims, "")
        .await
        .expect("落审计");

    let digest = audit_digest(&db, project_id)
        .await
        .expect("digest")
        .expect("非空");
    assert!(digest.contains("缺账号体系"), "{digest}");
    let session = build_session(
        &deps,
        project_id,
        crate::shared::interview_domain::MODE_QUESTIONNAIRE,
        1,
        None,
        Some(digest),
    );
    assert!(session.config.system_prompt.contains("当前完整性审计"));
    assert!(session.config.system_prompt.contains("缺账号体系"));
    assert!(
        session
            .config
            .system_prompt
            .contains("提问选题必须优先消化上述缺口")
    );

    std::fs::remove_dir_all(&ws_root).ok();
}
