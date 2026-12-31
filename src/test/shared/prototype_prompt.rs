//! prototype_prompt：输入装配 + 系统提示词拼装（纯内存单测 + 活体库采集用例）
//!
//! 覆盖目标: src::agent::prototype_prompt
//!
//! - build_prototype_system_prompt：PRD 全文在场、索引含全部产物与条目、
//!   组装方法论关键词、registry 索引注入与组件源码只读纪律（纯函数零依赖）
//! - collect_inputs：缺 PRD → Err（sealed 基线五类齐全是 seal 守卫保证的）
//!
//! write_assets/write_seeds 已随 ADR-024 种子废除删除，脚手架落位由
//! worker::scaffold::install_scaffold 承载，其用例见 src/test/worker/scaffold.rs

use sea_orm::{ActiveModelTrait, Set};

use crate::agent::prototype_prompt::{
    ArtifactIndexEntry, PrototypeInputs, RequirementIndexEntry, build_prototype_system_prompt,
    collect_inputs,
};
use crate::shared::artifact_domain::{self, RegisterInput};
use crate::shared::baseline_domain;
use crate::shared::models::artifact::ArtifactType;
use crate::shared::workspace_fs::WorkspaceFs;
use crate::test::common::{connect_test_db, seed_all_artifacts};

/// 纯函数：提示词包含 PRD 全文、两段索引、组装方法论关键词与 registry 索引注入
#[test]
fn system_prompt_contains_prd_indexes_and_methodology() {
    let inputs = PrototypeInputs {
        prd_markdown: "# PRD 标题\n这是 PRD 全文内容，独一无二标记 PRD-MARKER-12345。".to_string(),
        artifact_index: vec![
            ArtifactIndexEntry {
                artifact_type_label: "需求规格说明书",
                file_name: "srs.md".to_string(),
                relative_path: "artifacts/需求规格说明书/a.md".to_string(),
            },
            ArtifactIndexEntry {
                artifact_type_label: "用户故事文档",
                file_name: "story.md".to_string(),
                relative_path: "artifacts/用户故事/b.md".to_string(),
            },
        ],
        requirement_index: vec![
            RequirementIndexEntry {
                id: 1001,
                title: "商品管理".to_string(),
                story: "作为店主，我想要管理商品，以便维护货架".to_string(),
            },
            RequirementIndexEntry {
                id: 1002,
                title: "订单查询".to_string(),
                story: "作为店主，我想要查询订单，以便对账".to_string(),
            },
        ],
    };
    let prompt = build_prototype_system_prompt(&inputs);

    // PRD 全文在场
    assert!(
        prompt.contains("PRD-MARKER-12345"),
        "PRD 全文必须拼入系统提示词"
    );
    // 产物索引（类型 + read 路径）
    assert!(prompt.contains("需求规格说明书"));
    assert!(prompt.contains("artifacts/需求规格说明书/a.md"));
    assert!(prompt.contains("artifacts/用户故事/b.md"));
    // 条目索引（id + 标题 + 故事）
    assert!(prompt.contains("1001"));
    assert!(prompt.contains("商品管理"));
    assert!(prompt.contains("作为店主，我想要查询订单"));
    // 组装方法论关键词 + 输出契约（MPA 页面目录约定）
    assert!(prompt.contains("registry-index.json"), "脚手架索引指引");
    assert!(prompt.contains("src/pages/index/"), "示例页指引");
    assert!(prompt.contains("blueprint"), "先蓝图后页面");
    assert!(prompt.contains("覆盖矩阵"), "全覆盖 + 缺口显式声明");
    assert!(prompt.contains("prototype_build"), "构建回环工具在场");
    assert!(prompt.contains("src/pages/<page>/"), "页面目录约定");
    assert!(prompt.contains("prototype_work"), "落笔目录");
    // 视觉基座纪律（ADR-024：devl+coss 脚手架组装白名单）
    assert!(prompt.contains("最相近的 screen/block 派生"), "白名单派生纪律在场");
    assert!(
        prompt.contains("禁止凭记忆脑补组件 props"),
        "组件源码只读纪律在场"
    );
    assert!(prompt.contains("dashboard 驾驶舱"), "统计页图表化引导在场");
    assert!(prompt.contains("registry"), "组件索引段注入");
    // 旧种子表述归零（反断言钉死废弃红线：Tabler 种子已物理删除）
    assert!(!prompt.contains("tabler"), "Tabler 表述必须清除");
    assert!(!prompt.contains("_seeds"), "种子目录概念必须清除");
    assert!(!prompt.contains("纯 HTML"), "旧多文件纯 HTML 契约必须清除");
}

/// 采集：sealed 基线五产物 + baselined 条目 → PRD 全文 + 四产物索引 + 条目索引
#[tokio::test]
async fn collect_inputs_assembles_from_sealed_baseline() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = crate::shared::models::base::next_id();
    // workspace 与 seed_all_artifacts fixture 同根（产物文件登记自该根目录）
    let ws_root = std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}"));
    let ws = WorkspaceFs::open(&ws_root, project_id);

    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    // 种 5 类产物（PRD 种子内容带独有标记）
    let rows = seed_all_artifacts(&db, project_id).await;
    crate::test::common::seed_all_closed_audit(&db, project_id, b.id).await;
    baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect("定稿");

    // 种一条 baselined 条目（挂 sealed 基线、未删）
    let now = crate::shared::models::base::now_millis();
    let req = crate::shared::models::requirement::ActiveModel {
        id: Set(crate::shared::models::base::next_id()),
        project_id: Set(project_id),
        title: Set("种子条目".to_string()),
        story: Set("作为用户，我想要种子条目".to_string()),
        acceptance_criteria: Set(serde_json::json!([])),
        status: Set(crate::shared::models::requirement::RequirementStatus::Baselined),
        version: Set(1),
        origin_id: Set(0),
        baseline_id: Set(b.id),
        deleted_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("种条目");

    let inputs = collect_inputs(&db, &ws, b.id).await.expect("采集成功");
    let prd_row = rows
        .iter()
        .find(|r| r.artifact_type == ArtifactType::Prd)
        .expect("PRD 行");
    let prd_content = ws.read(&prd_row.relative_path).await.expect("读 PRD");
    let prd_text = String::from_utf8_lossy(&prd_content).to_string();
    assert_eq!(inputs.prd_markdown, prd_text, "PRD 全文一致");
    // 其余四产物索引（不含 PRD 不含 prototype）
    assert_eq!(inputs.artifact_index.len(), 4, "其余四产物");
    assert!(
        inputs
            .artifact_index
            .iter()
            .all(|a| !a.relative_path.contains("PRD")),
        "PRD 不进索引"
    );
    // 条目索引
    assert_eq!(inputs.requirement_index.len(), 1);
    assert_eq!(inputs.requirement_index[0].id, req.id);

    std::fs::remove_dir_all(&ws_root).ok();
}

/// PRD 登记行缺失 → Err（数据异常 fail-fast）
#[tokio::test]
async fn collect_inputs_fails_without_prd() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = crate::shared::models::base::next_id();
    let ws_root = std::env::temp_dir().join(format!("fde-proto-prompt-miss-{project_id}"));
    let ws = WorkspaceFs::open(&ws_root, project_id);
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");

    // 只登记 srs（缺 PRD）
    ws.write("docs/srs.md", "# 需求规格说明书\n内容".as_bytes())
        .await
        .expect("写 srs");
    artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "docs/srs.md".to_string(),
            artifact_type: ArtifactType::Specification,
        },
    )
    .await
    .expect("登记 srs");

    let err = collect_inputs(&db, &ws, b.id).await;
    assert!(err.is_err(), "缺 PRD 必须 fail-fast：{err:?}");

    std::fs::remove_dir_all(&ws_root).ok();
}
