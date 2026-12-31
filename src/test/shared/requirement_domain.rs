//! requirement_domain：条目写守卫链 + 自动登记 + 溯源 + 用户操作入口（ADR-004 修订）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::shared::requirement_domain

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::shared::baseline_domain;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::baseline_item::Entity as ItemEntity;
use crate::shared::models::requirement::{ActiveModel as ReqActive, RequirementStatus};
use crate::shared::models::requirement_source::{
    Column as SrcColumn, Entity as SrcEntity, SourceKind,
};
use crate::shared::requirement_domain::{
    self, RequirementPayload, RequirementView, SourceRef, UserOpError, WriteError, WriteOp,
};
use crate::test::common::{connect_test_db, seed_all_artifacts};

/// 标准载荷
fn payload(title: &str) -> RequirementPayload {
    RequirementPayload {
        title: title.to_string(),
        story: "作为仓库管理员，想要盘点库存，以便月底对账".to_string(),
        acceptance_criteria: json!(["Given 有库存 When 盘点 Then 生成报告"]),
        rationale: "客户在对话中明确提到盘点需求".to_string(),
        sources: vec![SourceRef {
            kind: SourceKind::Message,
            ref_id: 42,
            quote: Some("我想要月底能对账".to_string()),
        }],
    }
}

/// 预置项目 + 基线 #1（open）
async fn seed_open_baseline(db: &sea_orm::DatabaseConnection, project_id: i64) -> i64 {
    let b = baseline_domain::ensure_initial_baseline(db, project_id)
        .await
        .expect("建基线 #1");
    b.id
}

/// 插入一条指定状态的未删条目（挂指定基线，origin_id = 自身 id）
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
        title: Set("旧条目".to_string()),
        story: Set("作为操作员，想要导出报表，以便上报".to_string()),
        acceptance_criteria: Set(json!(["Given 有数据 When 导出 Then 生成 Excel"])),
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

/// 无 open 基线 → 三操作全部 NoOpenBaseline（条目只读守卫）
#[tokio::test]
async fn all_writes_rejected_without_open_baseline() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id(); // 无基线项目

    let err = requirement_domain::write_requirement(&db, project_id, WriteOp::Add, payload("新增"))
        .await
        .expect_err("Add 应拒绝");
    assert!(matches!(err, WriteError::NoOpenBaseline), "实际 {err:?}");

    let rid = seed_req(&db, project_id, 0, RequirementStatus::Confirmed).await;
    let err = requirement_domain::write_requirement(
        &db,
        project_id,
        WriteOp::Modify {
            requirement_id: rid,
        },
        payload("修改"),
    )
    .await
    .expect_err("Modify 应拒绝");
    assert!(matches!(err, WriteError::NoOpenBaseline));

    let err = requirement_domain::write_requirement(
        &db,
        project_id,
        WriteOp::Retire {
            requirement_id: rid,
        },
        payload("停用"),
    )
    .await
    .expect_err("Retire 应拒绝");
    assert!(matches!(err, WriteError::NoOpenBaseline));
}

/// Add → 条目 drafted/version=1 + 挂 active 基线 + origin_id=自身 id
/// + baseline_items(add) + sources 落库
#[tokio::test]
async fn add_writes_requirement_sources_and_registers_change() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline_id = seed_open_baseline(&db, project_id).await;

    let outcome =
        requirement_domain::write_requirement(&db, project_id, WriteOp::Add, payload("进销存"))
            .await
            .expect("Add 应成功");
    assert_eq!(outcome.requirement.status, RequirementStatus::Drafted);
    assert_eq!(outcome.requirement.version, 1);
    assert_eq!(
        outcome.requirement.baseline_id, baseline_id,
        "条目挂 active 基线"
    );
    assert_eq!(
        outcome.requirement.origin_id, outcome.requirement.id,
        "新链首 origin = 自身"
    );

    // 变更登记：operation=add，挂当前 open 基线
    assert_eq!(outcome.item.baseline_id, baseline_id);
    let item = ItemEntity::find_by_id(outcome.item.id)
        .one(&*db)
        .await
        .expect("查登记")
        .expect("登记行存在");
    assert_eq!(item.operation.as_str(), "add");
    assert_eq!(item.before_version, None);

    // 溯源落库
    let sources = SrcEntity::find()
        .filter(SrcColumn::RequirementId.eq(outcome.requirement.id))
        .all(&*db)
        .await
        .expect("查溯源");
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].kind, SourceKind::Message);
    assert_eq!(sources[0].quote.as_deref(), Some("我想要月底能对账"));
}

/// Modify confirmed 条目（active 基线内）→ drafted/version+1 + items(modify, before_version)
#[tokio::test]
async fn modify_confirmed_reopens_drafted_and_bumps_version() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline_id = seed_open_baseline(&db, project_id).await;
    let rid = seed_req(&db, project_id, baseline_id, RequirementStatus::Confirmed).await;

    let outcome = requirement_domain::write_requirement(
        &db,
        project_id,
        WriteOp::Modify {
            requirement_id: rid,
        },
        payload("盘点改造"),
    )
    .await
    .expect("Modify 应成功");
    assert_eq!(outcome.requirement.status, RequirementStatus::Drafted);
    assert_eq!(outcome.requirement.version, 2, "confirmed→drafted 版本 +1");
    assert_eq!(outcome.requirement.title, "盘点改造");
    assert_eq!(outcome.item.operation.as_str(), "modify");
    assert_eq!(outcome.item.before_version, Some(1));
}

/// Modify/Retire 目标不属 active 基线（baselined 行属 sealed 基线）→ NotFound
/// （终态禁写的第一道防线：scope 守卫让已归档行连操作面都没有）
#[tokio::test]
async fn modify_or_retire_out_of_scope_target_is_not_found() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline_id = seed_open_baseline(&db, project_id).await;
    let rid = seed_req(&db, project_id, baseline_id, RequirementStatus::Confirmed).await;

    // 定稿一版（条目 → baselined，脱离原基线 scope）并开新周期（有 open 基线）
    seed_all_artifacts(&db, project_id).await;
    crate::test::common::seed_all_closed_audit(&db, project_id, baseline_id).await;
    baseline_domain::seal_baseline(&db, project_id, baseline_id)
        .await
        .expect("定稿");
    baseline_domain::create_baseline(&db, project_id, "开新周期")
        .await
        .expect("新周期");

    let err = requirement_domain::write_requirement(
        &db,
        project_id,
        WriteOp::Modify {
            requirement_id: rid,
        },
        payload("变更重开"),
    )
    .await
    .expect_err("baselined 行 Modify 应 NotFound");
    assert!(
        matches!(err, WriteError::NotFound(id) if id == rid),
        "实际 {err:?}"
    );

    let err = requirement_domain::write_requirement(
        &db,
        project_id,
        WriteOp::Retire {
            requirement_id: rid,
        },
        payload("停用已归档"),
    )
    .await
    .expect_err("baselined 行 Retire 应 NotFound");
    assert!(matches!(err, WriteError::NotFound(_)));
}

/// Retire → deleted_at 置位 + items(retire)；只读列表过滤已删
#[tokio::test]
async fn retire_soft_deletes_and_registers() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline_id = seed_open_baseline(&db, project_id).await;
    let rid = seed_req(&db, project_id, baseline_id, RequirementStatus::Confirmed).await;

    let outcome = requirement_domain::write_requirement(
        &db,
        project_id,
        WriteOp::Retire {
            requirement_id: rid,
        },
        payload("停用旧条目"),
    )
    .await
    .expect("Retire 应成功");
    assert!(outcome.requirement.deleted_at.is_some());
    assert_eq!(outcome.item.operation.as_str(), "retire");

    // 只读查询过滤已删；详情 → NotFound
    let rows = requirement_domain::list_active_requirements(&db, project_id, None)
        .await
        .expect("列表");
    assert!(rows.iter().all(|r| r.id != rid), "已删条目不出现");
    let err = requirement_domain::get_requirement(&db, project_id, rid)
        .await
        .expect_err("详情应 404 语义");
    assert!(matches!(err, WriteError::NotFound(id) if id == rid));
}

/// sources 为空 / rationale 为空 → MissingSource（Agent 通道 fail-fast）
#[tokio::test]
async fn empty_sources_or_rationale_rejected() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    seed_open_baseline(&db, project_id).await;

    let mut p = payload("缺溯源");
    p.sources.clear();
    let err = requirement_domain::write_requirement(&db, project_id, WriteOp::Add, p)
        .await
        .expect_err("应拒绝");
    assert!(matches!(err, WriteError::MissingSource), "实际 {err:?}");

    let mut p = payload("缺缘由");
    p.rationale = "  ".to_string();
    let err = requirement_domain::write_requirement(&db, project_id, WriteOp::Add, p)
        .await
        .expect_err("应拒绝");
    assert!(matches!(err, WriteError::MissingSource));
}

/// Modify/Retire 目标不存在或已删 → NotFound
#[tokio::test]
async fn modify_or_retire_missing_target_not_found() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    seed_open_baseline(&db, project_id).await;

    let err = requirement_domain::write_requirement(
        &db,
        project_id,
        WriteOp::Modify {
            requirement_id: 999999,
        },
        payload("不存在"),
    )
    .await
    .expect_err("应 NotFound");
    assert!(matches!(err, WriteError::NotFound(999999)));
}

// ── 用户操作入口（ADR-004 修订）──

/// user_confirm：drafted→confirmed；已 confirmed 幂等原样返回；不落变更登记
#[tokio::test]
async fn user_confirm_transitions_and_is_idempotent() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline_id = seed_open_baseline(&db, project_id).await;
    let rid = seed_req(&db, project_id, baseline_id, RequirementStatus::Drafted).await;

    let confirmed = requirement_domain::user_confirm(&db, project_id, rid)
        .await
        .expect("确认应成功");
    assert_eq!(confirmed.status, RequirementStatus::Confirmed);
    assert_eq!(confirmed.version, 1, "确认不动版本");

    // 幂等：重复确认原样返回
    let again = requirement_domain::user_confirm(&db, project_id, rid)
        .await
        .expect("重复确认应幂等");
    assert_eq!(again.id, rid);
    assert_eq!(again.status, RequirementStatus::Confirmed);

    // 不落 baseline_items（状态拍板不是内容变更）
    let items = ItemEntity::find()
        .filter(crate::shared::models::baseline_item::Column::BaselineId.eq(baseline_id))
        .all(&*db)
        .await
        .expect("查登记");
    assert!(items.is_empty(), "确认不产生登记行");
}

/// user_rollback：confirmed→drafted version+1；drafted → NotConfirmed
#[tokio::test]
async fn user_rollback_requires_confirmed_state() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline_id = seed_open_baseline(&db, project_id).await;
    let confirmed = seed_req(&db, project_id, baseline_id, RequirementStatus::Confirmed).await;
    let drafted = seed_req(&db, project_id, baseline_id, RequirementStatus::Drafted).await;

    let rolled = requirement_domain::user_rollback(&db, project_id, confirmed)
        .await
        .expect("回退应成功");
    assert_eq!(rolled.status, RequirementStatus::Drafted);
    assert_eq!(rolled.version, 2, "回退重开版本 +1");

    let err = requirement_domain::user_rollback(&db, project_id, drafted)
        .await
        .expect_err("drafted 回退应拒绝");
    assert!(matches!(err, UserOpError::NotConfirmed), "实际 {err:?}");
}

/// user_retire：rationale 必填；sources 缺省合法（豁免口子只给用户通道）；
/// 登记 retire + before_version
#[tokio::test]
async fn user_retire_requires_rationale_and_exempts_sources() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline_id = seed_open_baseline(&db, project_id).await;
    let rid = seed_req(&db, project_id, baseline_id, RequirementStatus::Confirmed).await;

    // 空 rationale → RationaleRequired
    let err = requirement_domain::user_retire(&db, project_id, rid, "   ".to_string())
        .await
        .expect_err("空理由应拒绝");
    assert!(
        matches!(err, UserOpError::RationaleRequired),
        "实际 {err:?}"
    );

    // 合法废弃：无 sources 也放行（用户通道豁免）
    let outcome = requirement_domain::user_retire(&db, project_id, rid, "客户不要了".to_string())
        .await
        .expect("废弃应成功");
    assert!(outcome.requirement.deleted_at.is_some());
    assert_eq!(outcome.item.operation.as_str(), "retire");
    assert_eq!(
        outcome.item.rationale, "客户不要了",
        "人话理由落 baseline_items.rationale"
    );
    assert_eq!(
        outcome.item.before_version,
        Some(1),
        "retire 记 before_version"
    );

    // 溯源链为空（豁免 sources 校验的证据）
    let sources = SrcEntity::find()
        .filter(SrcColumn::RequirementId.eq(rid))
        .all(&*db)
        .await
        .expect("查溯源");
    assert!(sources.is_empty());
}

/// 用户操作 scope 守卫：无 open 基线 → NoOpenBaseline；baselined 行 → NotFound
#[tokio::test]
async fn user_ops_respect_scope_guards() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let baseline_id = seed_open_baseline(&db, project_id).await;
    let rid = seed_req(&db, project_id, baseline_id, RequirementStatus::Confirmed).await;

    // 无 open 基线（seal 后）→ NoOpenBaseline
    seed_all_artifacts(&db, project_id).await;
    crate::test::common::seed_all_closed_audit(&db, project_id, baseline_id).await;
    baseline_domain::seal_baseline(&db, project_id, baseline_id)
        .await
        .expect("定稿");
    let err = requirement_domain::user_confirm(&db, project_id, rid)
        .await
        .expect_err("无 open 基线应拒绝");
    assert!(matches!(err, UserOpError::NoOpenBaseline), "实际 {err:?}");

    // 开新周期（物化副本 confirmed 属 active）→ 原条目 baselined 越 scope → NotFound
    let b2 = baseline_domain::create_baseline(&db, project_id, "新周期")
        .await
        .expect("v2");
    let err = requirement_domain::user_confirm(&db, project_id, rid)
        .await
        .expect_err("baselined 行越 scope 应拒绝");
    assert!(
        matches!(err, UserOpError::NotFound(id) if id == rid),
        "实际 {err:?}"
    );

    // 副本（属 active 基线）可确认
    let copies = crate::shared::models::requirement::Entity::find()
        .filter(crate::shared::models::requirement::Column::BaselineId.eq(b2.id))
        .all(&*db)
        .await
        .expect("查副本");
    let confirmed = requirement_domain::user_confirm(&db, project_id, copies[0].id)
        .await
        .expect("副本确认应成功");
    assert_eq!(confirmed.status, RequirementStatus::Confirmed);
}

/// 列表 scope：Active 只含 active（或最新）基线未删；Retired 只含已删行
#[tokio::test]
async fn list_views_scope_active_and_retired() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let b1 = seed_open_baseline(&db, project_id).await;
    let live = seed_req(&db, project_id, b1, RequirementStatus::Confirmed).await;
    seed_req(&db, project_id, b1, RequirementStatus::Drafted).await;
    let gone = seed_req(&db, project_id, b1, RequirementStatus::Confirmed).await;

    // 软删 gone
    crate::shared::models::requirement::ActiveModel {
        id: Set(gone),
        deleted_at: Set(Some(now_millis())),
        ..Default::default()
    }
    .update(&*db)
    .await
    .expect("软删");

    // Active：active 基线未删条目
    let active =
        requirement_domain::list_requirements(&db, project_id, RequirementView::Active, None)
            .await
            .expect("Active 列表");
    assert_eq!(active.len(), 2);
    assert!(active.iter().any(|r| r.id == live));
    assert!(active.iter().all(|r| r.id != gone), "已删行不出现在 Active");

    // Active + baselineId：服务端按指定基线圈定（本测试只有一条基线，结果同上）
    let scoped =
        requirement_domain::list_requirements(&db, project_id, RequirementView::Active, Some(b1))
            .await
            .expect("指定基线列表");
    assert_eq!(scoped.len(), 2);
    assert!(scoped.iter().all(|r| r.baseline_id == b1));

    // Active + 未知 baselineId：跨项目/不存在 id → 空集
    let empty =
        requirement_domain::list_requirements(&db, project_id, RequirementView::Active, Some(0))
            .await
            .expect("未知基线列表");
    assert!(empty.is_empty());

    // Retired：只含已删行（无基线过滤）
    let retired =
        requirement_domain::list_requirements(&db, project_id, RequirementView::Retired, None)
            .await
            .expect("Retired 列表");
    assert_eq!(retired.len(), 1);
    assert_eq!(retired[0].id, gone);

    // DTO：camelCase 字段齐全（baselineId/originId 注入）
    assert_eq!(active[0].baseline_id, b1);
    assert_eq!(active[0].origin_id, active[0].id);
}
