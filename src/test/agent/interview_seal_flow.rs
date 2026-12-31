//! interview_seal_flow：interview 模式定稿收口对话管线（ADR-019 决策 1 修订）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: ToolRegistry::interview() 挂载 ask_user + baseline_seal 后的全链路：
//! 出卷（ask_user purpose=baseline_seal 挂起）→ 用户提交（种已提交确认卷，
//! 提交路径由 gateway 侧 baseline_seal_flow 覆盖）→ baseline_seal 工具闭合成功。

use sea_orm::EntityTrait;
use serde_json::json;
use std::sync::Arc;

use crate::agent::tools::{ToolContext, ToolRegistry};
use crate::test::agent::baseline_tools::{
    audit_text_all_closed, register_all_artifacts, seed_gate_req, seed_submitted_seal_round,
};
use crate::test::common::{MockProvider, connect_test_db, step_text};

/// interview registry 挂载断言：ask_user + baseline_seal 全模式统一挂载；
/// artifact_registry 补挂（ADR-019 决策 1 修订 2026-12-15），开周期类仍不挂
#[test]
fn interview_registry_mounts_ask_user_and_baseline_seal() {
    let reg = ToolRegistry::interview();
    assert!(reg.get("ask_user").is_some(), "interview 应挂 ask_user");
    assert!(
        reg.get("baseline_seal").is_some(),
        "interview 应挂 baseline_seal"
    );
    assert!(reg.get("interview_question").is_some());
    assert!(reg.get("interview_answer").is_some());
    assert!(reg.get("requirement_write").is_some());
    assert!(reg.get("requirement_query").is_some());
    assert!(reg.get("workspace_files").is_some());
    assert!(
        reg.get("artifact_registry").is_some(),
        "产物登记应挂载（seal 产物守卫前置）"
    );
    assert!(reg.get("baseline_create").is_none(), "开周期不是模型权");
    assert!(reg.get("baseline_query").is_none());
}

/// interview 模式 seal 全链路：ask_user 出定稿确认卷挂起 → 确认卷已提交 →
/// baseline_seal（interview registry）内联审计全闭合 → 基线定稿
#[tokio::test]
async fn interview_mode_seal_full_chain_via_conversation_tools() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = crate::shared::models::base::next_id();
    let baseline = crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let r1 = seed_gate_req(
        &db,
        project_id,
        baseline.id,
        crate::shared::models::requirement::RequirementStatus::Confirmed,
    )
    .await;
    let ws_root = std::env::temp_dir().join(format!("fde-interview-seal-{project_id}"));

    // ctx 带 mock 审计者（audit_text_all_closed 证据 = 真实条目 id）
    let llm = crate::test::common::test_resolver(
        &db,
        Arc::new(MockProvider::new(vec![step_text(&audit_text_all_closed(
            vec![r1],
        ))])),
    )
    .await;
    let ctx = ToolContext {
        session_id: "s-interview".to_string(),
        project_id,
        workspace: ws_root.clone(),
        batch: 1,
        turn: 1,
        db: Some(db.clone()),
        run_id: Some(777),
        llm: Some(llm),
        prototype_build: None,
    };

    let reg = ToolRegistry::interview();

    // 1. 出定稿确认卷 → HITL 挂起（purpose=baseline_seal 软提示不拦截）
    let res = reg
        .get("ask_user")
        .expect("ask_user 应存在")
        .call(
            json!({"purpose": "baseline_seal", "questions": [{"text": "确认定稿当前基线？"}]}),
            &ctx,
        )
        .await;
    assert!(res.suspended, "出确认卷应挂起：{}", res.content);
    assert!(!res.is_error);

    // 2. 用户确认提交（种已提交定稿卷；gateway submit 受理路径另有覆盖）
    seed_submitted_seal_round(&db, project_id, baseline.id).await;

    // 3. 模型调 baseline_seal（interview registry）→ 审计全闭合 → 事务定稿
    register_all_artifacts(project_id, &db, &ws_root).await;
    let res = reg
        .get("baseline_seal")
        .expect("baseline_seal 应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(!res.is_error, "interview 模式闭合应成功：{}", res.content);
    assert!(
        res.content.contains("基线已定稿"),
        "定稿文案：{}",
        res.content
    );

    let b = crate::shared::models::baseline::Entity::find_by_id(baseline.id)
        .one(&*db)
        .await
        .expect("查基线")
        .expect("存在");
    assert_eq!(
        b.status,
        crate::shared::models::baseline::BaselineStatus::Sealed
    );
    std::fs::remove_dir_all(&ws_root).ok();
}
