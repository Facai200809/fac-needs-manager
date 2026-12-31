//! artifact_prototype：Prototype 枚举 + register_prototype 目录搬运登记（ADR-021/024）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::shared::artifact_domain::register_prototype / find_prototype
//!
//! 测试清单 = 计划 08 语义清单 + ADR-024 登记口径（源 = prototype_work/dist 构建产物）：
//! 枚举序列化双向 + as_dir_name；首次登记搬运（只含 dist 子树、入口 index.html 可预览）；
//! 覆盖清目录；入口缺失拒绝；sealed 例外只放行 prototype（五类仍拒）；非 sealed 拒绝；
//! 源目录缺失；路径越界；find_prototype 精确命中/跨项目隔离。

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};

use crate::shared::artifact_domain::{self, ArtifactError, PrototypeRegisterInput, RegisterInput};
use crate::shared::baseline_domain;
use crate::shared::models::artifact::{ArtifactType, Entity as ArtifactEntity};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::baseline::{ActiveModel as BaselineActive, BaselineStatus};
use crate::shared::models::project;
use crate::shared::workspace_fs::WorkspaceFs;
use crate::test::common::{connect_test_db, seed_all_artifacts};

fn pid() -> i64 {
    next_id()
}

fn test_ws(project_id: i64) -> WorkspaceFs {
    let root = std::env::temp_dir().join(format!("fde-proto-artifact-{project_id}"));
    WorkspaceFs::open(&root, project_id)
}

/// 建项目行（保持数据一致性）
async fn seed_project(db: &sea_orm::DatabaseConnection, project_id: i64) {
    let now = now_millis();
    project::ActiveModel {
        id: Set(project_id),
        name: Set("原型测试".to_string()),
        description: Set(String::new()),
        created_at: Set(now),
        updated_at: Set(now),
        mode: Set(crate::shared::interview_domain::MODE_QUESTIONNAIRE.to_string()),
        speaker_map: Set(None),
        deleted_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建项目");
}

/// 直接种一条 sealed 基线行（绕过 seal 守卫链——本文件测的是原型登记不是 seal）
async fn seed_sealed_baseline(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    version_no: i32,
) -> i64 {
    let b = BaselineActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        version_no: Set(version_no),
        snapshot: Set(serde_json::json!([])),
        diff_from: Set(None),
        status: Set(BaselineStatus::Sealed),
        created_at: Set(now_millis()),
    }
    .insert(db)
    .await
    .expect("种 sealed 基线");
    b.id
}

/// 种一条 open 基线行
async fn seed_open_baseline(db: &sea_orm::DatabaseConnection, project_id: i64) -> i64 {
    let b = BaselineActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        version_no: Set(1),
        snapshot: Set(serde_json::json!([])),
        diff_from: Set(None),
        status: Set(BaselineStatus::Open),
        created_at: Set(now_millis()),
    }
    .insert(db)
    .await
    .expect("种 open 基线");
    b.id
}

/// 枚举序列化：Prototype ↔ "prototype" 双向；as_dir_name 为 ASCII
#[test]
fn prototype_enum_roundtrip() {
    assert_eq!(ArtifactType::Prototype.as_str(), "prototype");
    assert_eq!(
        ArtifactType::parse("prototype"),
        Some(ArtifactType::Prototype)
    );
    assert_eq!(
        serde_json::to_value(ArtifactType::Prototype).expect("序列化"),
        serde_json::json!("prototype")
    );
    let deserialized: ArtifactType =
        serde_json::from_value(serde_json::json!("prototype")).expect("反序列化");
    assert_eq!(deserialized, ArtifactType::Prototype);
    assert_eq!(
        ArtifactType::Prototype.as_dir_name(),
        "prototype",
        "ASCII 目录名"
    );
    assert_eq!(ArtifactType::Prototype.as_label(), "产品原型");
}

/// 首次登记：sealed 基线 + prototype_work/dist 构建产物 → 只搬 dist 子树到
/// artifacts/prototype/baseline{n}/、relative_path 指向入口 index.html、INSERT
#[tokio::test]
async fn register_prototype_moves_dir_and_inserts_row() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    seed_project(&db, project_id).await;
    let baseline_id = seed_sealed_baseline(&db, project_id, 2).await;
    let ws = test_ws(project_id);

    ws.write("prototype_work/dist/index.html", "<html>入口</html>".as_bytes())
        .await
        .expect("写入口");
    ws.write("prototype_work/dist/assets/app.css", b"body{}")
        .await
        .expect("写资源");
    // 源码目录同在 prototype_work 下：TSX 源码留 workspace 供迭代，不进产物
    ws.write("prototype_work/src/pages/list/index.html", b"<html>src</html>")
        .await
        .expect("写源码页");

    let model = artifact_domain::register_prototype(
        &db,
        &ws,
        PrototypeRegisterInput {
            source_dir_rel_path: "prototype_work/dist".to_string(),
            baseline_id,
        },
    )
    .await
    .expect("登记成功");

    assert_eq!(model.artifact_type, ArtifactType::Prototype);
    assert_eq!(model.baseline_id, baseline_id);
    assert_eq!(model.project_id, project_id);
    assert_eq!(
        model.relative_path, "artifacts/prototype/baseline2/index.html",
        "入口 index.html 完整相对路径"
    );
    // dist 子树已搬运（源删、目标在）
    assert!(
        !ws.exists("prototype_work/dist/index.html")
            .await
            .expect("探测源")
    );
    assert!(
        ws.exists("artifacts/prototype/baseline2/index.html")
            .await
            .expect("探测目标")
    );
    assert!(
        ws.exists("artifacts/prototype/baseline2/assets/app.css")
            .await
            .expect("探测目标资源")
    );
    // 只搬 dist 子树：dist 外的源码既不搬也不删
    assert!(
        !ws.exists("artifacts/prototype/baseline2/src/pages/list/index.html")
            .await
            .expect("探测源码越界")
    );
    assert!(
        ws.exists("prototype_work/src/pages/list/index.html")
            .await
            .expect("探测源码残留"),
        "源码留 workspace 供对话迭代复用"
    );
    // 登记行恰好一条
    let rows = ArtifactEntity::find()
        .filter(crate::shared::models::artifact::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查登记行");
    assert_eq!(rows.len(), 1);
}

/// 覆盖登记：预置旧文件 → 二次登记后目录内旧文件不存在（清目录防脏页面暴露）
#[tokio::test]
async fn register_prototype_overwrite_clears_stale_files() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    seed_project(&db, project_id).await;
    let baseline_id = seed_sealed_baseline(&db, project_id, 1).await;
    let ws = test_ws(project_id);

    ws.write("prototype_work/dist/index.html", b"<html>v1</html>")
        .await
        .expect("写 v1");
    let first = artifact_domain::register_prototype(
        &db,
        &ws,
        PrototypeRegisterInput {
            source_dir_rel_path: "prototype_work/dist".to_string(),
            baseline_id,
        },
    )
    .await
    .expect("首次登记");

    // 预置残留旧文件（v1 的页面，v2 已不再产出）
    ws.write("artifacts/prototype/baseline1/stale.css", b"old")
        .await
        .expect("写残留");
    ws.write("prototype_work/dist/index.html", b"<html>v2</html>")
        .await
        .expect("写 v2");

    let second = artifact_domain::register_prototype(
        &db,
        &ws,
        PrototypeRegisterInput {
            source_dir_rel_path: "prototype_work/dist".to_string(),
            baseline_id,
        },
    )
    .await
    .expect("覆盖登记");

    assert_eq!(
        first.id, second.id,
        "同 (基线, prototype) 是 UPDATE 不是 INSERT"
    );
    assert!(
        !ws.exists("artifacts/prototype/baseline1/stale.css")
            .await
            .expect("探测残留"),
        "覆盖登记必须清目录防旧文件残留暴露给预览"
    );
    let content = ws
        .read("artifacts/prototype/baseline1/index.html")
        .await
        .expect("读覆盖后入口");
    assert_eq!(content, b"<html>v2</html>".to_vec(), "新内容替换旧内容");
}

/// 入口缺失：dist 有文件但没有 index.html → SourceMissing（登记出死链必须 fail-fast）
#[tokio::test]
async fn register_prototype_rejects_missing_entry() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    seed_project(&db, project_id).await;
    let baseline_id = seed_sealed_baseline(&db, project_id, 1).await;
    let ws = test_ws(project_id);
    // 构建产物存在但入口被改名/漏出：源目录非空，仅入口缺失
    ws.write("prototype_work/dist/assets/app.js", b"console.log('x')")
        .await
        .expect("写资源");

    let err = artifact_domain::register_prototype(
        &db,
        &ws,
        PrototypeRegisterInput {
            source_dir_rel_path: "prototype_work/dist".to_string(),
            baseline_id,
        },
    )
    .await
    .expect_err("缺入口应拒绝");
    match &err {
        ArtifactError::SourceMissing(p) => assert_eq!(
            p, "prototype_work/dist/index.html",
            "报错应指向缺失的入口文件"
        ),
        other => panic!("应为 SourceMissing，实际 {other:?}"),
    }
    // 拒绝时不产生登记行、也不动源目录
    assert!(
        ws.exists("prototype_work/dist/assets/app.js")
            .await
            .expect("探测源"),
        "拒绝路径不得搬运/删除源文件"
    );
    let rows = ArtifactEntity::find()
        .filter(crate::shared::models::artifact::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查登记行");
    assert!(rows.is_empty(), "拒绝路径不得落登记行");
}

/// sealed 例外只放行 prototype：register_artifact(acceptance) 对 sealed 基线仍拒绝
#[tokio::test]
async fn sealed_exception_only_for_prototype() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    seed_project(&db, project_id).await;
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    seed_all_artifacts(&db, project_id).await;
    crate::test::common::seed_all_closed_audit(&db, project_id, b.id).await;
    baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect("定稿");
    let ws = test_ws(project_id);

    // 五类对 sealed 基线仍拒绝（例外不扩大）
    ws.write("docs/a.md", b"# A".as_slice())
        .await
        .expect("写源");
    let err = artifact_domain::register_artifact(
        &db,
        &ws,
        project_id,
        RegisterInput {
            source_rel_path: "docs/a.md".to_string(),
            artifact_type: ArtifactType::Acceptance,
        },
    )
    .await
    .expect_err("五类应拒绝");
    assert!(matches!(err, ArtifactError::BaselineSealed), "实际 {err:?}");

    // prototype 对同一 sealed 基线放行
    ws.write("prototype_work/dist/index.html", b"<html>ok</html>")
        .await
        .expect("写入口");
    artifact_domain::register_prototype(
        &db,
        &ws,
        PrototypeRegisterInput {
            source_dir_rel_path: "prototype_work/dist".to_string(),
            baseline_id: b.id,
        },
    )
    .await
    .expect("prototype 放行");
}

/// 非 sealed 基线（open）→ PrototypeBaselineNotSealed
#[tokio::test]
async fn register_prototype_rejects_open_baseline() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    seed_project(&db, project_id).await;
    let baseline_id = seed_open_baseline(&db, project_id).await;
    let ws = test_ws(project_id);
    ws.write("prototype_work/dist/index.html", b"<html>x</html>")
        .await
        .expect("写入口");

    let err = artifact_domain::register_prototype(
        &db,
        &ws,
        PrototypeRegisterInput {
            source_dir_rel_path: "prototype_work/dist".to_string(),
            baseline_id,
        },
    )
    .await
    .expect_err("open 基线应拒绝");
    assert!(
        matches!(err, ArtifactError::PrototypeBaselineNotSealed),
        "实际 {err:?}"
    );
}

/// 源目录缺失（无文件）→ SourceMissing
#[tokio::test]
async fn register_prototype_rejects_missing_source_dir() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    seed_project(&db, project_id).await;
    let baseline_id = seed_sealed_baseline(&db, project_id, 1).await;
    let ws = test_ws(project_id);

    let err = artifact_domain::register_prototype(
        &db,
        &ws,
        PrototypeRegisterInput {
            source_dir_rel_path: "prototype_work/dist".to_string(),
            baseline_id,
        },
    )
    .await
    .expect_err("空源目录应拒绝");
    assert!(
        matches!(err, ArtifactError::SourceMissing(_)),
        "实际 {err:?}"
    );
}

/// 路径越界（`../`）→ InvalidPath
#[tokio::test]
async fn register_prototype_rejects_escape_path() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    seed_project(&db, project_id).await;
    let baseline_id = seed_sealed_baseline(&db, project_id, 1).await;
    let ws = test_ws(project_id);

    let err = artifact_domain::register_prototype(
        &db,
        &ws,
        PrototypeRegisterInput {
            source_dir_rel_path: "../escape".to_string(),
            baseline_id,
        },
    )
    .await
    .expect_err("越界路径应拒绝");
    assert!(matches!(err, ArtifactError::InvalidPath(_)), "实际 {err:?}");
}

/// find_prototype：按 baseline 精确命中 / 无行 None / 跨项目隔离
#[tokio::test]
async fn find_prototype_scopes() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    seed_project(&db, project_id).await;
    let baseline_id = seed_sealed_baseline(&db, project_id, 1).await;
    let other_baseline = seed_sealed_baseline(&db, project_id, 2).await;
    let ws = test_ws(project_id);
    ws.write("prototype_work/dist/index.html", b"<html>x</html>")
        .await
        .expect("写入口");

    // 无行 → None
    let none = artifact_domain::find_prototype(&db, project_id, baseline_id)
        .await
        .expect("查询");
    assert!(none.is_none());

    let model = artifact_domain::register_prototype(
        &db,
        &ws,
        PrototypeRegisterInput {
            source_dir_rel_path: "prototype_work/dist".to_string(),
            baseline_id,
        },
    )
    .await
    .expect("登记");

    // 精确命中
    let hit = artifact_domain::find_prototype(&db, project_id, baseline_id)
        .await
        .expect("查询")
        .expect("命中");
    assert_eq!(hit.id, model.id);

    // 其他基线 → None
    let miss = artifact_domain::find_prototype(&db, project_id, other_baseline)
        .await
        .expect("查询");
    assert!(miss.is_none());

    // 跨项目隔离
    let other_project = pid();
    seed_project(&db, other_project).await;
    let cross = artifact_domain::find_prototype(&db, other_project, baseline_id)
        .await
        .expect("查询");
    assert!(cross.is_none(), "跨项目不可见");
}
