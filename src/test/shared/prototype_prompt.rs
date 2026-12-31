//! prototype_prompt：输入装配 + 系统提示词拼装（纯内存单测 + 活体库采集用例）
//!
//! 覆盖目标: src::agent::prototype_prompt
//!
//! - build_prototype_system_prompt：PRD 全文在场、索引含全部产物与条目、
//!   三步方法论关键词、种子路径指引、Tabler 资产引用与白名单纪律（纯函数零依赖）
//! - collect_inputs：缺 PRD → Err（sealed 基线五类齐全是 seal 守卫保证的）
//! - write_assets：Tabler 资产直落 prototype_work/assets/
//! - write_seeds：六骨架 + blueprint 落盘 _seeds/

use sea_orm::{ActiveModelTrait, Set};

use crate::agent::prototype_prompt::{
    ArtifactIndexEntry, PrototypeInputs, RequirementIndexEntry, SEEDS_DIR,
    build_prototype_system_prompt, collect_inputs, write_assets, write_seeds,
};
use crate::shared::artifact_domain::{self, RegisterInput};
use crate::shared::baseline_domain;
use crate::shared::models::artifact::ArtifactType;
use crate::shared::workspace_fs::WorkspaceFs;
use crate::test::common::{connect_test_db, seed_all_artifacts};

/// 纯函数：提示词包含 PRD 全文、两段索引、三步方法论关键词与种子路径指引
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
    let prompt = build_prototype_system_prompt(&inputs, SEEDS_DIR);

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
    // 三步方法论关键词 + 输出契约 + 种子路径指引
    assert!(prompt.contains("blueprint"), "先蓝图后页面");
    assert!(prompt.contains("覆盖矩阵"), "全覆盖 + 缺口显式声明");
    assert!(prompt.contains("index.html"), "入口唯一");
    assert!(prompt.contains("prototype_work"), "落笔目录");
    assert!(prompt.contains("_seeds"), "种子路径指引");
    // Tabler 视觉基座硬约束（ADR-023）
    assert!(
        prompt.contains("assets/css/tabler.min.css"),
        "资产引用约定在场"
    );
    assert!(prompt.contains("最相近的骨架派生"), "白名单派生纪律在场");
    assert!(prompt.contains("禁止自造类名"), "类名白名单硬约束在场");
    assert!(prompt.contains("布局纪律"), "布局方法论段在场");
    // 旧种子表述归零（反断言钉死废弃红线：design.css 已物理删除）
    assert!(!prompt.contains("design.css"), "旧种子表述必须清除");
    assert!(!prompt.contains("不做视觉高保真"), "自限表述必须清除");
    assert!(!prompt.contains("中性默认样式"), "自限表述必须清除");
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

/// write_assets：Tabler 四件资产直落 prototype_work/assets/（幂等覆盖）
#[tokio::test]
async fn write_assets_materializes_tabler_assets() {
    let root = std::env::temp_dir().join(format!("fde-proto-assets-{}", std::process::id()));
    let ws = WorkspaceFs::open(&root, 1);

    write_assets(&ws).await.expect("落盘资产");
    for path in [
        "prototype_work/assets/css/tabler.min.css",
        "prototype_work/assets/css/tabler-themes.min.css",
        "prototype_work/assets/css/tabler-vendors.min.css",
        "prototype_work/assets/js/tabler.min.js",
    ] {
        assert!(ws.exists(path).await.expect("探测资产"), "缺 {path}");
        let content = ws.read(path).await.expect("读资产");
        assert!(!content.is_empty(), "{path} 不应为空");
    }
    // 主样式体积量级锚点（官方构建产物 ~780KB，防误放空壳/截断文件）
    let css = ws
        .read("prototype_work/assets/css/tabler.min.css")
        .await
        .expect("读主样式");
    assert!(
        css.len() > 500_000,
        "主样式应为官方完整构建产物：{}",
        css.len()
    );

    std::fs::remove_dir_all(&root).ok();
}

/// write_seeds：六骨架 + blueprint 落盘 _seeds/（幂等覆盖）
#[tokio::test]
async fn write_seeds_materializes_all_seed_files() {
    let root = std::env::temp_dir().join(format!("fde-proto-seeds-{}", std::process::id()));
    let ws = WorkspaceFs::open(&root, 1);

    let dir = write_seeds(&ws).await.expect("落盘种子");
    assert_eq!(dir, SEEDS_DIR);

    for name in [
        "blueprint-template.md",
        "home.html",
        "list.html",
        "detail.html",
        "form.html",
        "sign-in.html",
        "empty.html",
    ] {
        let path = format!("{SEEDS_DIR}/{name}");
        assert!(ws.exists(&path).await.expect("探测种子"), "缺 {path}");
        let content = ws.read(&path).await.expect("读种子");
        assert!(!content.is_empty(), "{path} 不应为空");
    }
    // blueprint 模板含覆盖矩阵表头（输出契约锚点）
    let blueprint = String::from_utf8_lossy(
        &ws.read(&format!("{SEEDS_DIR}/blueprint-template.md"))
            .await
            .expect("读 blueprint"),
    )
    .to_string();
    assert!(blueprint.contains("页面清单 × 需求覆盖矩阵"), "矩阵表头");
    assert!(blueprint.contains("迭代记录"), "迭代记录段（迭代占位地基）");

    // 骨架页引用 Tabler 资产相对路径且无外链（assets 预置纪律）
    for name in ["home.html", "list.html"] {
        let html = String::from_utf8_lossy(
            &ws.read(&format!("{SEEDS_DIR}/{name}"))
                .await
                .expect("读骨架"),
        )
        .to_string();
        assert!(
            html.contains("href=\"assets/css/tabler.min.css\""),
            "{name} 必须引用 assets/css/tabler.min.css"
        );
        assert!(!html.contains("https://"), "{name} 禁止外链");
    }

    std::fs::remove_dir_all(&root).ok();
}
