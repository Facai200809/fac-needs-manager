//! artifact_registry_tool：两参工具行为（ADR-012）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::agent::tools::artifact_registry

use serde_json::json;

use crate::agent::tools::{Tool, ToolContext, ToolRegistry};
use crate::shared::baseline_domain;
use crate::shared::workspace_fs::WorkspaceFs;
use crate::test::common::connect_test_db;

fn pid() -> i64 {
    crate::shared::models::base::next_id()
}

/// 工具上下文（ctx.workspace 是 WorkspaceFs 派生的项目根，与 runner 组装口径一致）
fn ctx(
    project_id: i64,
    ws_root: std::path::PathBuf,
    db: sea_orm::DatabaseConnection,
) -> ToolContext {
    let project_root = WorkspaceFs::open(&ws_root, project_id)
        .project_root()
        .to_path_buf();
    ToolContext {
        session_id: "test".to_string(),
        project_id,
        workspace: project_root,
        batch: 1,
        turn: 1,
        db: Some(db),
        run_id: Some(1),
        llm: None,
        prototype_build: None,
    }
}

/// spec 注册（九件）+ input_schema 两参校验
#[tokio::test]
async fn spec_is_registered_with_two_required_params() {
    let registry = ToolRegistry::v1();
    let spec = registry
        .get("artifact_registry")
        .expect("artifact_registry 已注册")
        .spec();
    assert_eq!(
        spec.input_schema["required"],
        json!(["path", "artifact_type"])
    );
    assert_eq!(
        spec.input_schema["properties"]["artifact_type"]["enum"],
        json!(["srs", "prd", "user_story", "use_case_set", "acceptance"])
    );
}

/// 无 open 基线 → error 结果（引导文案，非 panic）
#[tokio::test]
async fn no_open_baseline_returns_error_guidance() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let ws_root = std::env::temp_dir().join(format!("fde-artifact-tool-{project_id}"));
    let tool_ctx = ctx(project_id, ws_root, db.clone());

    let result = Tool::call(
        &crate::agent::tools::artifact_registry::ArtifactRegistry,
        json!({"path": "docs/srs.md", "artifact_type": "srs"}),
        &tool_ctx,
    )
    .await;
    assert!(result.is_error, "无 open 基线应为 error 结果");
    assert!(result.content.contains("变更周期"), "引导文案 {result:?}");
}

/// 成功 → ok 结果含 finalPath（源文件已被搬运，模型须引用最终路径）
#[tokio::test]
async fn success_returns_ok_with_final_path() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let ws_root = std::env::temp_dir().join(format!("fde-artifact-tool-{project_id}"));
    baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let ws = WorkspaceFs::open(&ws_root, project_id);
    ws.write("docs/srs.md", b"# SRS".as_slice())
        .await
        .expect("写源");
    let tool_ctx = ctx(project_id, ws_root, (*db).clone());

    let result = Tool::call(
        &crate::agent::tools::artifact_registry::ArtifactRegistry,
        json!({"path": "docs/srs.md", "artifact_type": "srs"}),
        &tool_ctx,
    )
    .await;
    assert!(!result.is_error, "登记应成功 {result:?}");
    assert!(
        result.content.contains("finalPath"),
        "结果含 finalPath {result:?}"
    );
    assert!(
        result.content.contains("versionNo"),
        "结果含 versionNo {result:?}"
    );
}

/// 源文件不存在 → error 结果（引导先落盘）
#[tokio::test]
async fn missing_source_returns_error_guidance() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let ws_root = std::env::temp_dir().join(format!("fde-artifact-tool-{project_id}"));
    baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let tool_ctx = ctx(project_id, ws_root, (*db).clone());

    let result = Tool::call(
        &crate::agent::tools::artifact_registry::ArtifactRegistry,
        json!({"path": "docs/ghost.md", "artifact_type": "prd"}),
        &tool_ctx,
    )
    .await;
    assert!(result.is_error, "源不存在应为 error 结果");
    assert!(result.content.contains("不存在"), "引导文案 {result:?}");
}

/// 非法 artifact_type → error 结果（可选项引导）
#[tokio::test]
async fn unknown_artifact_type_returns_error_guidance() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let tool_ctx = ctx(project_id, std::env::temp_dir(), (*db).clone());

    let result = Tool::call(
        &crate::agent::tools::artifact_registry::ArtifactRegistry,
        json!({"path": "docs/x.md", "artifact_type": "unknown"}),
        &tool_ctx,
    )
    .await;
    assert!(result.is_error);
    assert!(
        result.content.contains("use_case_set"),
        "可选类型引导 {result:?}"
    );
}
