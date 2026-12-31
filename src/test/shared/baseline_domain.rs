//! baseline_domain：基线生命周期守卫 + 周期物化（ADR-011）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::shared::baseline_domain

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::shared::baseline_domain::{self, BaselineError};
use crate::shared::models::artifact::ArtifactType;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::baseline::{BaselineStatus, Entity as BaselineEntity};
use crate::shared::models::baseline_item::Entity as ItemEntity;
use crate::shared::models::requirement::{
    ActiveModel as ReqActive, Column as ReqColumn, Entity as ReqEntity, RequirementStatus,
};
use crate::shared::models::requirement_source::{
    ActiveModel as SrcActive, Column as SrcColumn, Entity as SrcEntity, SourceKind,
};
use crate::test::common::{connect_test_db, seed_all_artifacts, seed_all_closed_audit};

/// 预置项目（不落库行也可直接用雪花 id 当 project_id，领域服务只按 id 过滤）
fn pid() -> i64 {
    next_id()
}

/// 插入一条指定状态的未删条目（挂指定基线；origin_id = 自身 id 链首语义）
async fn seed_req(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    baseline_id: i64,
    status: RequirementStatus,
) -> i64 {
    let now = now_millis();
    let id = next_id();
    ReqActive {
        id: Set(id),
        project_id: Set(project_id),
        title: Set("库存盘点".to_string()),
        story: Set("作为仓库管理员，想要盘点库存，以便月底对账".to_string()),
        acceptance_criteria: Set(json!(["Given 有库存 When 盘点 Then 生成报告"])),
        status: Set(status),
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

/// 给条目挂一条溯源（物化 sources 随行复制用例）
async fn seed_source(db: &sea_orm::DatabaseConnection, requirement_id: i64) {
    SrcActive {
        id: Set(next_id()),
        requirement_id: Set(requirement_id),
        kind: Set(SourceKind::Message),
        ref_id: Set(42),
        quote: Set(Some("我想要月底能对账".to_string())),
        created_at: Set(now_millis()),
    }
    .insert(db)
    .await
    .expect("插溯源");
}

/// ensure_initial_baseline 幂等（重复调用不建第二条）+ create_baseline OpenExists
#[tokio::test]
async fn ensure_initial_is_idempotent_and_create_guards_open_exists() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();

    let first = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    assert_eq!(first.version_no, 1);
    assert_eq!(first.status, BaselineStatus::Open);
    let again = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("幂等重复调用");
    assert_eq!(again.id, first.id, "重复调用返回既有首条");

    // 已有 open 基线 → OpenExists
    let err = baseline_domain::create_baseline(&db, project_id, "重复开周期")
        .await
        .expect_err("OpenExists");
    assert!(matches!(err, BaselineError::OpenExists));
}

/// version_no 顺延（1→2→3）：定稿后才能开新周期；首周期（无 sealed 历史）物化 0 条
#[tokio::test]
async fn version_no_increments_across_cycles() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();

    let b1 = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b1.id).await;
    let sealed1 = baseline_domain::seal_baseline(&db, project_id, b1.id)
        .await
        .expect("空基线可定稿");
    assert_eq!(sealed1.status, BaselineStatus::Sealed);

    let b2 = baseline_domain::create_baseline(&db, project_id, "第二周期")
        .await
        .expect("v2");
    assert_eq!(b2.version_no, 2);
    // 无 sealed 条目历史 → 物化 0 条（ensure_initial 场景覆盖同一分支）
    let rows = ReqEntity::find()
        .filter(ReqColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查条目");
    assert!(rows.is_empty(), "空历史物化 0 条");
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b2.id).await;
    baseline_domain::seal_baseline(&db, project_id, b2.id)
        .await
        .expect("v2 定稿");
    let b3 = baseline_domain::create_baseline(&db, project_id, "第三周期")
        .await
        .expect("v3");
    assert_eq!(b3.version_no, 3);
}

/// create_baseline 物化（copy-on-open）：副本数 = 最新 sealed 基线未删条目数；
/// origin_id 继承链首；version 顺延；status=confirmed（未动过不阻塞 seal）；sources 随行复制
#[tokio::test]
async fn create_baseline_materializes_latest_sealed_entries() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();

    let b1 = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    let r1 = seed_req(&db, project_id, b1.id, RequirementStatus::Confirmed).await;
    seed_source(&db, r1).await;
    let r2 = seed_req(&db, project_id, b1.id, RequirementStatus::Confirmed).await;
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b1.id).await;
    baseline_domain::seal_baseline(&db, project_id, b1.id)
        .await
        .expect("v1 定稿");

    // r1 第一定稿前先改一版内容，验证 version 顺延
    let row = ReqEntity::find_by_id(r1)
        .one(&*db)
        .await
        .expect("查")
        .expect("存在");
    crate::shared::models::requirement::ActiveModel {
        id: Set(row.id),
        version: Set(3),
        ..Default::default()
    }
    .update(&*db)
    .await
    .expect("改版本");

    let b2 = baseline_domain::create_baseline(&db, project_id, "开新周期")
        .await
        .expect("v2");
    let copies = ReqEntity::find()
        .filter(ReqColumn::ProjectId.eq(project_id))
        .filter(ReqColumn::BaselineId.eq(b2.id))
        .all(&*db)
        .await
        .expect("查副本");
    assert_eq!(copies.len(), 2, "副本数 = sealed 基线未删条目数");

    for copy in &copies {
        let sources = SrcEntity::find()
            .filter(SrcColumn::RequirementId.eq(copy.id))
            .all(&*db)
            .await
            .expect("查副本溯源");
        assert_eq!(
            copy.status,
            RequirementStatus::Confirmed,
            "副本置 confirmed"
        );
        assert_eq!(copy.baseline_id, b2.id);
        if copy.origin_id == r1 {
            assert_eq!(copy.version, 3, "version 跨周期顺延");
            assert_eq!(sources.len(), 1, "sources 随行复制");
        } else {
            assert_eq!(copy.origin_id, r2, "origin_id 继承链首");
            assert_eq!(copy.version, 1);
            assert_eq!(sources.len(), 0);
        }
    }

    // 副本 confirmed 不计 pending；pending 只数 open 基线 drafted
    let pending = baseline_domain::pending_count(&*db, project_id)
        .await
        .expect("pending");
    assert_eq!(pending, 0, "副本 confirmed 不计入 pending");
}

/// 物化排除 retired 行（废弃即终态，removed 在 diff 中自然出现）
#[tokio::test]
async fn materialize_excludes_retired_entries() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();

    let b1 = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    let keep = seed_req(&db, project_id, b1.id, RequirementStatus::Confirmed).await;
    let gone = seed_req(&db, project_id, b1.id, RequirementStatus::Confirmed).await;
    // 软删 gone（等价 retire 语义）
    let row = ReqEntity::find_by_id(gone)
        .one(&*db)
        .await
        .expect("查")
        .expect("存在");
    crate::shared::models::requirement::ActiveModel {
        id: Set(row.id),
        deleted_at: Set(Some(now_millis())),
        ..Default::default()
    }
    .update(&*db)
    .await
    .expect("软删");
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b1.id).await;
    baseline_domain::seal_baseline(&db, project_id, b1.id)
        .await
        .expect("v1 定稿");

    let b2 = baseline_domain::create_baseline(&db, project_id, "新周期")
        .await
        .expect("v2");
    let copies = ReqEntity::find()
        .filter(ReqColumn::ProjectId.eq(project_id))
        .filter(ReqColumn::BaselineId.eq(b2.id))
        .all(&*db)
        .await
        .expect("查副本");
    assert_eq!(copies.len(), 1, "retired 行不复制");
    assert_eq!(copies[0].origin_id, keep);
}

/// pending_count：只数 open 基线 drafted；无 open 基线 → 0
#[tokio::test]
async fn pending_count_only_counts_drafted_in_open_baseline() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();

    // 无任何基线 → 0
    let pending = baseline_domain::pending_count(&*db, project_id)
        .await
        .expect("pending");
    assert_eq!(pending, 0);

    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    seed_req(&db, project_id, b.id, RequirementStatus::Drafted).await;
    seed_req(&db, project_id, b.id, RequirementStatus::Drafted).await;
    seed_req(&db, project_id, b.id, RequirementStatus::Confirmed).await;
    // 别的项目的条目不计入（baseline_id scope 隔离）
    seed_req(&db, next_id(), next_id(), RequirementStatus::Drafted).await;

    let pending = baseline_domain::pending_count(&*db, project_id)
        .await
        .expect("pending");
    assert_eq!(pending, 2, "只数 open 基线 drafted");
}

/// seal：open 基线存在 drafted → UnconfirmedItems，且基线仍 open（无部分生效）
#[tokio::test]
async fn seal_rejects_unconfirmed_items_and_stays_open() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    seed_req(&db, project_id, b.id, RequirementStatus::Confirmed).await;
    seed_req(&db, project_id, b.id, RequirementStatus::Drafted).await;
    // 审计门禁先于条目闭合校验：补种子才能到达 UnconfirmedItems 分支
    seed_all_closed_audit(&db, project_id, b.id).await;

    let err = baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect_err("应拒绝定稿");
    assert!(
        matches!(err, BaselineError::UnconfirmedItems(1)),
        "实际 {err:?}"
    );

    // 无部分生效：基线仍 open，条目未被流转
    let row = BaselineEntity::find_by_id(b.id)
        .one(&*db)
        .await
        .expect("查基线")
        .expect("存在");
    assert_eq!(row.status, BaselineStatus::Open);
    let confirmed = ReqEntity::find()
        .filter(ReqColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查条目");
    assert!(
        confirmed
            .iter()
            .any(|r| r.status == RequirementStatus::Confirmed),
        "条目未被动"
    );
}

/// seal：open 基线全 confirmed → 全员 transition baselined；快照注入 originId；
/// 与上一版 sealed 快照按 origin_id 匹配 diff（added/removed/updated）
#[tokio::test]
async fn seal_freezes_snapshot_with_origin_id_and_diffs_by_origin() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();

    let b1 = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    let r1 = seed_req(&db, project_id, b1.id, RequirementStatus::Confirmed).await;
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b1.id).await;
    let sealed1 = baseline_domain::seal_baseline(&db, project_id, b1.id)
        .await
        .expect("定稿");
    assert_eq!(sealed1.status, BaselineStatus::Sealed);
    let snap1 = sealed1.snapshot.as_array().expect("快照数组").to_vec();
    assert_eq!(snap1.len(), 1);
    assert_eq!(snap1[0]["originId"], json!(r1), "快照注入 originId");
    assert_eq!(sealed1.diff_from, None, "首个基线无上一版 diff");
    // 条目流转：confirmed → baselined
    let r1_row = ReqEntity::find_by_id(r1)
        .one(&*db)
        .await
        .expect("查条目")
        .expect("存在");
    assert_eq!(r1_row.status, RequirementStatus::Baselined);

    // 第二周期：物化副本（confirmed，同 origin）+ 新增一条 confirmed 副本行
    let b2 = baseline_domain::create_baseline(&db, project_id, "新周期")
        .await
        .expect("v2");
    // 新增条目直接挂 b2（模拟 Add 语义：origin = 自身）
    let r2 = seed_req(&db, project_id, b2.id, RequirementStatus::Confirmed).await;
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b2.id).await;
    let sealed2 = baseline_domain::seal_baseline(&db, project_id, b2.id)
        .await
        .expect("定稿");
    let snap2 = sealed2.snapshot.as_array().expect("快照数组").to_vec();
    assert_eq!(snap2.len(), 2, "第二周期快照 = 副本 + 新增");
    let diff = sealed2.diff_from.expect("与上一版 diff");
    let added = diff["added"].as_array().expect("added 数组");
    assert_eq!(added.len(), 1, "新 origin 计 added");
    assert_eq!(added[0]["originId"], json!(r2));
    assert_eq!(diff["removed"].as_array().expect("removed").len(), 0);
    assert_eq!(
        diff["updated"].as_array().expect("updated").len(),
        0,
        "同 origin 未变更不计 updated"
    );
}

/// seal：同 origin 但 version/内容变更 → updated 段（按 origin_id 匹配）
#[tokio::test]
async fn seal_diff_flags_updated_when_origin_content_changes() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();

    let b1 = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    let r1 = seed_req(&db, project_id, b1.id, RequirementStatus::Confirmed).await;
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b1.id).await;
    baseline_domain::seal_baseline(&db, project_id, b1.id)
        .await
        .expect("v1 定稿");

    // 第二周期：副本存在但用户改了内容（version 变）
    let b2 = baseline_domain::create_baseline(&db, project_id, "新周期")
        .await
        .expect("v2");
    let copies = ReqEntity::find()
        .filter(ReqColumn::BaselineId.eq(b2.id))
        .all(&*db)
        .await
        .expect("查副本");
    assert_eq!(copies.len(), 1);
    crate::shared::models::requirement::ActiveModel {
        id: Set(copies[0].id),
        version: Set(copies[0].version + 1),
        title: Set("库存盘点（改）".to_string()),
        updated_at: Set(now_millis()),
        ..Default::default()
    }
    .update(&*db)
    .await
    .expect("改副本");
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b2.id).await;
    baseline_domain::seal_baseline(&db, project_id, b2.id)
        .await
        .expect("v2 定稿");
    let b2_sealed = BaselineEntity::find_by_id(b2.id)
        .one(&*db)
        .await
        .expect("查")
        .expect("存在");
    let diff = b2_sealed.diff_from.expect("diff");
    let updated = diff["updated"].as_array().expect("updated 数组");
    assert_eq!(updated.len(), 1, "同 origin 内容变 → updated");
    assert_eq!(
        updated[0]["from"]["originId"],
        json!(r1),
        "按 origin_id 对齐"
    );
    assert_eq!(updated[0]["to"]["title"], json!("库存盘点（改）"));
}

/// seal：对 sealed 基线再 seal → AlreadySealed
#[tokio::test]
async fn seal_on_sealed_baseline_conflicts() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b.id).await;
    baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect("首次定稿");
    let err = baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect_err("再 seal 应报 AlreadySealed");
    assert!(matches!(err, BaselineError::AlreadySealed));
}

/// 完整周期链：seal v1 → create v2（副本自动出现且 confirmed）→ 副本回退成 drafted
/// → UnconfirmedItems → 确认后 seal v2 成功（闭合硬纪律 + 物化消解 seal 死循环）
#[tokio::test]
async fn full_cycle_materialization_rollback_and_seal() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();

    let b1 = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    seed_req(&db, project_id, b1.id, RequirementStatus::Confirmed).await;
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b1.id).await;
    baseline_domain::seal_baseline(&db, project_id, b1.id)
        .await
        .expect("v1 定稿");

    let b2 = baseline_domain::create_baseline(&db, project_id, "变更周期")
        .await
        .expect("v2");
    let copies = ReqEntity::find()
        .filter(ReqColumn::BaselineId.eq(b2.id))
        .all(&*db)
        .await
        .expect("查副本");
    assert_eq!(copies.len(), 1);
    assert_eq!(
        copies[0].status,
        RequirementStatus::Confirmed,
        "副本为已确认"
    );
    // 审计门禁先于条目闭合校验：补种子才能到达 UnconfirmedItems 分支
    seed_all_closed_audit(&db, project_id, b2.id).await;

    // 用户回退副本 → drafted 阻塞 seal
    crate::shared::models::requirement::ActiveModel {
        id: Set(copies[0].id),
        status: Set(RequirementStatus::Drafted),
        updated_at: Set(now_millis()),
        ..Default::default()
    }
    .update(&*db)
    .await
    .expect("回退副本");
    let err = baseline_domain::seal_baseline(&db, project_id, b2.id)
        .await
        .expect_err("drafted 阻塞 seal");
    assert!(matches!(err, BaselineError::UnconfirmedItems(1)));

    // 重新确认 → seal 通过；变更登记已自动累积
    crate::shared::models::requirement::ActiveModel {
        id: Set(copies[0].id),
        status: Set(RequirementStatus::Confirmed),
        updated_at: Set(now_millis()),
        ..Default::default()
    }
    .update(&*db)
    .await
    .expect("再确认");
    seed_all_artifacts(&db, project_id).await;
    baseline_domain::seal_baseline(&db, project_id, b2.id)
        .await
        .expect("v2 定稿");
    let items = ItemEntity::find()
        .filter(crate::shared::models::baseline_item::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查登记");
    // 本用例未走 write 通道，登记为空是预期（登记只挂 add/modify/retire）
    assert!(items.is_empty());
}

/// seal 快照排除已删条目（retire 软删不入快照）
#[tokio::test]
async fn seal_snapshot_excludes_retired_entries() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    let keep = seed_req(&db, project_id, b.id, RequirementStatus::Confirmed).await;
    let gone = seed_req(&db, project_id, b.id, RequirementStatus::Confirmed).await;
    let row = ReqEntity::find_by_id(gone)
        .one(&*db)
        .await
        .expect("查")
        .expect("存在");
    crate::shared::models::requirement::ActiveModel {
        id: Set(row.id),
        deleted_at: Set(Some(now_millis())),
        ..Default::default()
    }
    .update(&*db)
    .await
    .expect("软删");

    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b.id).await;
    let sealed = baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect("定稿");
    let snap = sealed.snapshot.as_array().expect("快照数组").to_vec();
    assert_eq!(snap.len(), 1, "已删条目不入快照");
    assert_eq!(snap[0]["id"], json!(keep));
}

/// 产物闭合守卫 1（ADR-012 修订）：缺类拒闭合——登记 4 类（删 acceptance 行模拟缺类，
/// 守卫只读登记行与文件无关）→ MissingArtifacts 且基线仍 open（无部分生效）
#[tokio::test]
async fn seal_rejects_when_artifact_types_missing() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    seed_all_artifacts(&db, project_id).await;
    // 审计门禁先于产物守卫：补种子才能到达 MissingArtifacts 分支
    seed_all_closed_audit(&db, project_id, b.id).await;

    // 删掉 acceptance 登记行 → 缺 1 类
    let row = crate::shared::models::artifact::Entity::find()
        .filter(crate::shared::models::artifact::Column::BaselineId.eq(b.id))
        .filter(
            crate::shared::models::artifact::Column::ArtifactType
                .eq(ArtifactType::Acceptance.clone()),
        )
        .one(&*db)
        .await
        .expect("查登记行")
        .expect("acceptance 行存在");
    crate::shared::models::artifact::ActiveModel {
        id: Set(row.id),
        ..Default::default()
    }
    .delete(&*db)
    .await
    .expect("删登记行");

    let err = baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect_err("缺类应拒闭合");
    assert!(
        matches!(err, BaselineError::MissingArtifacts(ref m) if m.len() == 1 && m[0] == ArtifactType::Acceptance),
        "实际 {err:?}"
    );

    // 无部分生效：基线仍 open
    let row = BaselineEntity::find_by_id(b.id)
        .one(&*db)
        .await
        .expect("查基线")
        .expect("存在");
    assert_eq!(row.status, BaselineStatus::Open);
}

/// 产物闭合守卫 2（ADR-012 修订）：全齐放行——登记齐 5 类后 seal 成功
#[tokio::test]
async fn seal_succeeds_when_all_artifact_types_registered() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b.id).await;

    let sealed = baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect("五类齐全应放行");
    assert_eq!(sealed.status, BaselineStatus::Sealed);
}

/// 产物闭合守卫 3（ADR-012 修订）：每周期重新登记——v2 不继承 v1 产物，
/// 缺类拒绝（MissingArtifacts），补登记后放行（副本冗余允许，文件按周期隔离）
#[tokio::test]
async fn seal_requires_artifacts_registered_per_cycle() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let b1 = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    seed_all_artifacts(&db, project_id).await;
    seed_all_closed_audit(&db, project_id, b1.id).await;
    baseline_domain::seal_baseline(&db, project_id, b1.id)
        .await
        .expect("v1 定稿");

    let b2 = baseline_domain::create_baseline(&db, project_id, "第二周期")
        .await
        .expect("v2");
    // 审计门禁先于产物守卫：补种子才能到达 MissingArtifacts 分支
    seed_all_closed_audit(&db, project_id, b2.id).await;
    let err = baseline_domain::seal_baseline(&db, project_id, b2.id)
        .await
        .expect_err("不继承上一周期产物应拒绝");
    assert!(
        matches!(err, BaselineError::MissingArtifacts(_)),
        "实际 {err:?}"
    );

    seed_all_artifacts(&db, project_id).await;
    baseline_domain::seal_baseline(&db, project_id, b2.id)
        .await
        .expect("本周期补登记齐后放行");
}

/// seal 兜底校验 1（ADR-014 执行侧）：无 active 审计记录 → AuditGate（先于条目闭合校验）
#[tokio::test]
async fn seal_rejects_without_audit_record() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    seed_all_artifacts(&db, project_id).await;

    let err = baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect_err("无审计应拒绝定稿");
    match err {
        BaselineError::AuditGate(msg) => assert!(msg.contains("审计记录"), "实际 {msg}"),
        other => panic!("应报 AuditGate: {other:?}"),
    }
    // 无部分生效：基线仍 open
    let row = BaselineEntity::find_by_id(b.id)
        .one(&*db)
        .await
        .expect("查")
        .expect("存在");
    assert_eq!(row.status, BaselineStatus::Open);
}

/// seal 兜底校验 2（ADR-014 执行侧）：有审计但有 open 缺口 → AuditGate 携缺口清单；
/// 缺口带依据闭合（窗口②）后放行（gate 联动）
#[tokio::test]
async fn seal_gate_blocks_until_gap_closed_with_note() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("v1");
    let r1 = seed_req(&db, project_id, b.id, RequirementStatus::Confirmed).await;
    seed_all_artifacts(&db, project_id).await;

    // 七维全 closed 但 identity 带一个缺口 → gate = OpenGaps
    let dims: Vec<crate::shared::audit_domain::DimensionAudit> =
        crate::shared::audit_domain::AUDIT_DIMENSIONS
            .iter()
            .map(|(k, _, _)| crate::shared::audit_domain::DimensionAudit {
                key: k,
                status: crate::shared::audit_domain::DimensionStatus::Closed,
                evidence_ids: vec![r1],
                gaps: if *k == "identity" {
                    vec![crate::shared::audit_domain::GapDraft {
                        description: "缺账号体系".to_string(),
                        suggestion: "要不要登录？".to_string(),
                    }]
                } else {
                    vec![]
                },
            })
            .collect();
    crate::shared::audit_domain::record_audit(&db, project_id, Some(b.id), 1, 1, 1, &dims, "")
        .await
        .expect("种带缺口审计");

    let err = baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect_err("存在缺口应拒绝定稿");
    match err {
        BaselineError::AuditGate(msg) => {
            assert!(msg.contains("[身份权限]"), "缺口清单含维度名：{msg}");
            assert!(msg.contains("缺账号体系"), "缺口清单含描述：{msg}");
        }
        other => panic!("应报 AuditGate: {other:?}"),
    }

    // 窗口②带依据闭合 → gate 转 AllClosed → seal 放行
    let gap = crate::shared::models::gap_item::Entity::find()
        .filter(crate::shared::models::gap_item::Column::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查缺口")
        .expect("缺口行");
    crate::shared::audit_domain::close_gap(&db, gap.id, "本期不做，用户已确认")
        .await
        .expect("闭合缺口");
    let sealed = baseline_domain::seal_baseline(&db, project_id, b.id)
        .await
        .expect("缺口闭合后应放行");
    assert_eq!(sealed.status, BaselineStatus::Sealed);
}

/// seal_blocked_status 推导（确认权交互的持久化真源）：无确认卷 → 不阻断；
/// 确认卷 + OpenGaps 审计 → 不阻断（覆盖面问题不出确认卡）；确认卷 + 全闭合
/// 审计 + 条目未确认 → 阻断(unconfirmedCount)；条目全确认 → 不阻断
#[tokio::test]
async fn seal_blocked_status_derives_from_gate_and_confirm_round() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = pid();
    let b = baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let r1 = seed_req(&db, project_id, b.id, RequirementStatus::Drafted).await;

    // 无已提交定稿确认卷 → 不阻断（模型尚未尝试定稿）
    let s = baseline_domain::seal_blocked_status(&*db, project_id)
        .await
        .expect("推导");
    assert!(!s.blocked, "无确认卷不应阻断");

    // 确认卷 + 审计有缺口（OpenGaps，覆盖面问题）→ 不出确认卡
    let dims: Vec<crate::shared::audit_domain::DimensionAudit> =
        crate::shared::audit_domain::AUDIT_DIMENSIONS
            .iter()
            .map(|(k, _, _)| crate::shared::audit_domain::DimensionAudit {
                key: k,
                status: crate::shared::audit_domain::DimensionStatus::Closed,
                evidence_ids: vec![r1],
                gaps: if *k == "identity" {
                    vec![crate::shared::audit_domain::GapDraft {
                        description: "缺账号体系".to_string(),
                        suggestion: "要不要登录？".to_string(),
                    }]
                } else {
                    vec![]
                },
            })
            .collect();
    crate::shared::audit_domain::record_audit(&db, project_id, Some(b.id), 1, 1, 1, &dims, "")
        .await
        .expect("种带缺口审计");
    let s = baseline_domain::seal_blocked_status(&*db, project_id)
        .await
        .expect("推导");
    assert!(!s.blocked, "OpenGaps 不属于确认权阻断展示态");

    // 确认卷 + 全闭合审计（缺口随复核闭合）+ drafted 条目 → 阻断（unconfirmedCount=1）
    let now = now_millis();
    use crate::shared::models::questionnaire_round::{
        ActiveModel as RoundActive, RoundPurpose, RoundStatus,
    };
    RoundActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        run_id: Set(777),
        batch: Set(1),
        turn: Set(Some(1)),
        summary: Set(None),
        status: Set(RoundStatus::Submitted),
        tool_use_ids: Set(json!([])),
        purpose: Set(RoundPurpose::BaselineSeal),
        baseline_id: Set(Some(b.id)),
        created_at: Set(now),
        submitted_at: Set(Some(now)),
    }
    .insert(&*db)
    .await
    .expect("种定稿确认卷");
    // 全闭合审计经 record_audit 落库（缺口随对账闭合）→ gate 转 AllClosed
    let closed_dims: Vec<crate::shared::audit_domain::DimensionAudit> =
        crate::shared::audit_domain::AUDIT_DIMENSIONS
            .iter()
            .map(|(k, _, _)| crate::shared::audit_domain::DimensionAudit {
                key: k,
                status: crate::shared::audit_domain::DimensionStatus::Closed,
                evidence_ids: vec![r1],
                gaps: vec![],
            })
            .collect();
    crate::shared::audit_domain::record_audit(
        &db,
        project_id,
        Some(b.id),
        1,
        1,
        2,
        &closed_dims,
        "",
    )
    .await
    .expect("种全闭合审计");
    let s = baseline_domain::seal_blocked_status(&*db, project_id)
        .await
        .expect("推导");
    assert!(s.blocked, "条目未确认应阻断");
    assert_eq!(s.unconfirmed_count, 1);
    assert_eq!(s.gap_count, 0);

    // 条目确认 → 不阻断（展示态随之消失，前端 refetch 即收敛）
    ReqActive {
        id: Set(r1),
        status: Set(RequirementStatus::Confirmed),
        updated_at: Set(now_millis()),
        ..Default::default()
    }
    .update(&*db)
    .await
    .expect("确认条目");
    let s = baseline_domain::seal_blocked_status(&*db, project_id)
        .await
        .expect("推导");
    assert!(!s.blocked, "条目全确认后不应再阻断");
}
