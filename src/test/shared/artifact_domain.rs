//! artifact_domain：产物登记守卫与覆盖语义（ADR-012）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::shared::artifact_domain
//!
//! 测试清单 = ADR-012 语义清单：无 open 基线 → NoOpenBaseline；登记搬运 +
//! 源删除；同 (基线,类型) 覆盖无新行；sealed 后 BaselineSealed；SourceMissing /
//! InvalidPath；list 联查 version_no 正确。

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::shared::artifact_domain::{self, ArtifactError, RegisterInput};
use crate::shared::baseline_domain;
use crate::shared::models::artifact::{ArtifactType, Entity as ArtifactEntity};
use crate::shared::models::base::next_id;
use crate::shared::workspace_fs::WorkspaceFs;
use crate::test::common::{connect_test_db, seed_all_artifacts};

fn pid() -> i64 {
    next_id()
}

/// 独立临时工作空间（每测一目录，避免相互可见）
fn test_ws(project_id: i64) -> WorkspaceFs {
    let root = std::env::temp_dir().join(format!("fde-artifact-{project_id}"));
    WorkspaceFs::open(&root, project_id)
}

/// 无 open 基线（从未开周期）→ NoOpenBaseline
#[tokio::test]
async fn register_without_any_baseline_rejects() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let ws = test_ws(project_id);

    let err = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "docs/srs.md".to_string(),
            artifact_type: ArtifactType::Specification,
        },
    )
    .await
    .expect_err("应拒绝");
    assert!(matches!(err, ArtifactError::NoOpenBaseline), "实际 {err:?}");
}

/// 登记：源文件搬运到 artifacts/{type_dir}/{日期}-baseline{n}.{ext}，源文件删除
#[tokio::test]
async fn register_moves_source_and_inserts_row() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let ws = test_ws(project_id);
    baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");

    ws.write("docs/srs.md", "# 需求规格说明书\n内容".as_bytes())
        .await
        .expect("写源文件");

    let (m, version_no) = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "docs/srs.md".to_string(),
            artifact_type: ArtifactType::Specification,
        },
    )
    .await
    .expect("登记成功");
    assert_eq!(version_no, 1);
    assert_eq!(m.artifact_type, ArtifactType::Specification);
    assert!(
        m.relative_path.starts_with("artifacts/需求规格说明书/"),
        "目标路径 {m:?}"
    );
    assert!(m.relative_path.ends_with("-baseline1.md"), "目标路径 {m:?}");
    assert_eq!(m.file_name, "需求规格说明书", "md 展示名取文档首个标题");

    // 源已删、目标存在
    assert!(
        !ws.exists("docs/srs.md").await.expect("探测源"),
        "源文件应被搬运删除"
    );
    assert!(
        ws.exists(&m.relative_path).await.expect("探测目标"),
        "目标文件存在"
    );
}

/// md 展示名摘取：AI 生成的真实标题（含全角括号/版本号）直接成为 file_name，
/// 避免同类型产物全部同名；无标题文档回退类型标签
#[tokio::test]
async fn register_md_file_name_uses_document_title() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let ws = test_ws(project_id);
    baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");

    // AI 真实标题（含全角括号与版本号）
    ws.write(
        "d1.md",
        "# 验收标准文档（Gherkin，V2.2 细化版）\n\n正文".as_bytes(),
    )
    .await
    .expect("写源1");
    let (m1, _) = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "d1.md".to_string(),
            artifact_type: ArtifactType::Acceptance,
        },
    )
    .await
    .expect("登记1");
    assert_eq!(m1.file_name, "验收标准文档（Gherkin，V2.2 细化版）");

    // 首个非空行不是标题 → 不拿正文当标题，回退类型标签
    ws.write("d2.md", "正文第一句不是标题\n\n# 后面的标题不算".as_bytes())
        .await
        .expect("写源2");
    let (m2, _) = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "d2.md".to_string(),
            artifact_type: ArtifactType::Acceptance,
        },
    )
    .await
    .expect("登记2");
    assert_eq!(m2.file_name, "验收标准文档.md", "无标题回退类型标签");
}

/// 同 (基线,类型) 二次登记 → 覆盖：登记行路径更新 + 新文件替换 + 无新行
#[tokio::test]
async fn register_same_type_overwrites_without_new_row() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let ws = test_ws(project_id);
    baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");

    ws.write("drafts/v1.md", "第一版".as_bytes())
        .await
        .expect("写源1");
    let (first, _) = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "drafts/v1.md".to_string(),
            artifact_type: ArtifactType::UserStory,
        },
    )
    .await
    .expect("首次登记");

    ws.write("drafts/v2.md", "第二版".as_bytes())
        .await
        .expect("写源2");
    let (second, _) = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "drafts/v2.md".to_string(),
            artifact_type: ArtifactType::UserStory,
        },
    )
    .await
    .expect("覆盖登记");

    assert_eq!(first.id, second.id, "同 (基线,类型) 是 UPDATE 不是 INSERT");
    // 目标名公式 {日期}-baseline{n}.{ext}：同日同基线覆盖目标路径相同（文件原地替换），
    // 跨日/跨周期才产生新路径——语义关键是内容被替换 + 无新行
    let rows = ArtifactEntity::find()
        .filter(crate::shared::models::artifact::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查登记行");
    assert_eq!(rows.len(), 1, "唯一索引兜底，无重复行");
    let content = ws.read(&second.relative_path).await.expect("读覆盖后文件");
    assert_eq!(content, "第二版".as_bytes(), "新文件替换旧文件");
}

/// sealed 基线 → register 一律 BaselineSealed（含对新类型的首次登记）
#[tokio::test]
async fn register_after_seal_is_frozen() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let ws = test_ws(project_id);
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    seed_all_artifacts(&db, project_id).await;
    crate::test::common::seed_all_closed_audit(&db, project_id, b.id).await;
    baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect("定稿");

    ws.write("docs/prd.md", b"PRD".as_slice())
        .await
        .expect("写源");
    let err = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "docs/prd.md".to_string(),
            artifact_type: ArtifactType::Prd,
        },
    )
    .await
    .expect_err("应拒绝");
    assert!(matches!(err, ArtifactError::BaselineSealed), "实际 {err:?}");
}

/// 源文件不存在 → SourceMissing；越界路径 → InvalidPath
#[tokio::test]
async fn register_rejects_missing_source_and_escape_path() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let ws = test_ws(project_id);
    baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");

    let err = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "docs/ghost.md".to_string(),
            artifact_type: ArtifactType::Acceptance,
        },
    )
    .await
    .expect_err("源不存在应拒绝");
    assert!(
        matches!(err, ArtifactError::SourceMissing(_)),
        "实际 {err:?}"
    );

    let err = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "../escape.md".to_string(),
            artifact_type: ArtifactType::Acceptance,
        },
    )
    .await
    .expect_err("越界路径应拒绝");
    assert!(matches!(err, ArtifactError::InvalidPath(_)), "实际 {err:?}");
}

/// list_artifacts 联查 baseline_version_no 正确（updated_at 降序）
#[tokio::test]
async fn list_joins_baseline_version_no() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let ws = test_ws(project_id);
    let b1 = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    seed_all_artifacts(&db, project_id).await;
    crate::test::common::seed_all_closed_audit(&db, project_id, b1.id).await;
    baseline_domain::seal_baseline(&db, project_id, b1.id)
        .await
        .expect("定稿 v1");
    let _b2 = baseline_domain::create_baseline(&db, project_id, "第二周期")
        .await
        .expect("开 v2");

    ws.write("docs/a.md", b"a".as_slice()).await.expect("写源");
    ws.write("docs/b.md", b"b".as_slice()).await.expect("写源");
    let (srs, _) = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "docs/a.md".to_string(),
            artifact_type: ArtifactType::Specification,
        },
    )
    .await
    .expect("登记 srs");
    let (_, _) = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "docs/b.md".to_string(),
            artifact_type: ArtifactType::UseCaseSet,
        },
    )
    .await
    .expect("登记用例集");

    let list = artifact_domain::list_artifacts(&db, project_id)
        .await
        .expect("列表");
    // v1 周期产物种子 5 行（守卫 fixture 登记）+ 本周期登记 2 行
    assert_eq!(list.len(), 7);
    let srs_out = list.iter().find(|a| a.id == srs.id).expect("srs 行");
    assert_eq!(srs_out.baseline_version_no, 2, "归属 open 基线 v2");
    assert_eq!(srs_out.type_label, "需求规格说明书");
    assert_eq!(srs_out.artifact_type, "srs");
    // updated_at 降序：后登记的在前
    assert!(list[0].updated_at >= list[1].updated_at);
}
