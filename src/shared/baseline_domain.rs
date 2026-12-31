//! 基线生命周期唯一入口（ADR-011）
//!
//! 所有基线写操作必须经本模块：create（守卫单一活跃）/ seal（唯一定稿入口，
//! 条目流转 + 快照冻结 + 状态翻转同事务）/ ensure_initial（项目创建挂接基线 #1）。
//! 变更登记（baseline_items）写入口 insert_item 收拢为 pub(crate)——只允许
//! requirement_domain 调用（写入自动登记），杜绝独立登记通道漏登。

use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction,
    EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
    strum::IntoEnumIterator,
};
use serde_json::{Value, json};
use std::collections::HashSet;

use crate::shared::events::{EV_BASELINE_SEALED, RunEvent, notify_event};
use crate::shared::models::artifact::{self, ArtifactType};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::baseline::{self, ActiveModel as BaselineActive, BaselineStatus};
use crate::shared::models::baseline_item::{self, ActiveModel as ItemActive, ChangeOp};
use crate::shared::models::requirement::{self, RequirementStatus};
use crate::shared::models::requirement_source;
use crate::shared::schema::api::{BaselineItemOut, BaselineOut};
use crate::shared::state;

/// 基线领域错误
#[derive(Debug, thiserror::Error)]
pub enum BaselineError {
    #[error("已有进行中的基线（open），定稿后才能开新周期")]
    OpenExists,
    #[error("基线不存在")]
    NotFound,
    #[error("基线已定稿，不可再变更")]
    AlreadySealed,
    #[error("存在 {0} 个未确认条目，全部 confirmed 后才能定稿")]
    UnconfirmedItems(i64),
    /// 产物闭合守卫（ADR-012 修订）：缺这些产物类型，登记齐全部产物（五类）后才能定稿。
    /// 变体携带类型向量而非字符串——调用方（gateway 409 文案 / 测试断言）可拿到
    /// 结构化缺项做中文 label 组装与 matches! 匹配
    #[error("产物未登记齐，登记齐全部产物类型（五类）后才能定稿")]
    MissingArtifacts(Vec<ArtifactType>),
    /// 完整性门禁（ADR-014 双落点之执行侧兜底）：携带缺口摘要文本
    /// （NoAudit 提示或 OpenGaps 的 `[维度] 描述 → 建议提问` 清单）
    #[error("完整性门禁未通过: {0}")]
    AuditGate(String),
    #[error(transparent)]
    Audit(#[from] crate::shared::audit_domain::AuditError),
    #[error(transparent)]
    Db(#[from] sea_orm::DbErr),
    #[error(transparent)]
    State(#[from] crate::shared::state::StateError),
    #[error(transparent)]
    Notify(#[from] anyhow::Error),
}

/// 项目创建时挂接基线 #1（幂等：已有任何基线则直接返回既有首条）。
/// 泛型 ConnectionTrait：create_project 在项目 insert 的同事务内传入 tx。
pub async fn ensure_initial_baseline(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<baseline::Model, BaselineError> {
    if let Some(existing) = baseline::Entity::find()
        .filter(baseline::Column::ProjectId.eq(project_id))
        .order_by_asc(baseline::Column::VersionNo)
        .one(db)
        .await?
    {
        return Ok(existing);
    }
    let model = BaselineActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        version_no: Set(1),
        // seal 事务内冻结快照；create 时仅空数组占位
        snapshot: Set(json!([])),
        diff_from: Set(None),
        status: Set(BaselineStatus::Open),
        created_at: Set(now_millis()),
    }
    .insert(db)
    .await?;
    Ok(model)
}

/// 新开变更周期（守卫：无 open 基线才可创建；version_no = max + 1）。
/// 同事务整集物化上一 sealed 基线的未删条目（copy-on-open，ADR-011）：
/// 副本行与空基线行原子生效——"有基线无条目"的中间态会让条目只读守卫把资产锁死。
/// 快照在 seal 事务内冻结，create 只落空占位。
pub async fn create_baseline(
    db: &DatabaseConnection,
    project_id: i64,
    reason: &str,
) -> Result<baseline::Model, BaselineError> {
    if active_baseline(db, project_id).await?.is_some() {
        return Err(BaselineError::OpenExists);
    }
    let max_version = baseline::Entity::find()
        .filter(baseline::Column::ProjectId.eq(project_id))
        .order_by_desc(baseline::Column::VersionNo)
        .one(db)
        .await?
        .map(|b| b.version_no)
        .unwrap_or(0);
    tracing::info!(project_id, reason = %reason, "新开变更周期");

    // 建基线行 + 物化副本同事务：任一环节失败整体回滚（无半物化状态）
    let tx = db.begin().await?;
    let model = BaselineActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        version_no: Set(max_version + 1),
        snapshot: Set(json!([])),
        diff_from: Set(None),
        status: Set(BaselineStatus::Open),
        created_at: Set(now_millis()),
    }
    .insert(&tx)
    .await?;
    let materialized = materialize_from_latest_sealed(&tx, project_id, model.id).await?;
    tx.commit().await?;

    tracing::info!(
        project_id,
        baseline_id = model.id,
        materialized,
        "变更周期已建立（含物化）"
    );
    Ok(model)
}

/// 周期物化（copy-on-open）：把最新 sealed 基线的全部未删条目复制为副本行，
/// 挂到新 open 基线（与 baseline_create 同事务调用，ADR-011）。
///
/// 副本语义：status = Confirmed（未动过的行不阻塞新周期 seal，物化模型消解
/// seal 死循环的关键）；origin_id 继承链首（跨周期同一性）；version 顺延；
/// title/story/acceptance_criteria 原样；sources 随行复制。
/// retured 行不复制——removed 在 diff 中自然出现（废弃即终态，无需墓碑）。
/// 无 sealed 历史（首周期）→ 返回 0，不报错（覆盖 ensure_initial_baseline 场景）。
pub(crate) async fn materialize_from_latest_sealed(
    tx: &DatabaseTransaction,
    project_id: i64,
    new_baseline_id: i64,
) -> Result<u64, BaselineError> {
    // 最新 sealed 基线（project 相同、status=sealed、version_no 最大）
    let Some(sealed) = baseline::Entity::find()
        .filter(baseline::Column::ProjectId.eq(project_id))
        .filter(baseline::Column::Status.eq(BaselineStatus::Sealed))
        .order_by_desc(baseline::Column::VersionNo)
        .one(tx)
        .await?
    else {
        return Ok(0);
    };

    // 该基线全部未删条目
    let sources_rows = requirement::Entity::find()
        .filter(requirement::Column::ProjectId.eq(project_id))
        .filter(requirement::Column::BaselineId.eq(sealed.id))
        .filter(requirement::Column::DeletedAt.is_null())
        .order_by_asc(requirement::Column::CreatedAt)
        .all(tx)
        .await?;
    if sources_rows.is_empty() {
        return Ok(0);
    }

    let now = now_millis();
    for src in &sources_rows {
        let copy = requirement::ActiveModel {
            id: Set(next_id()),
            project_id: Set(project_id),
            title: Set(src.title.clone()),
            story: Set(src.story.clone()),
            acceptance_criteria: Set(src.acceptance_criteria.clone()),
            // 副本置 confirmed 而非 drafted：baselined 无出边（步骤 02），
            // 未动过的行本就应视为已确认
            status: Set(RequirementStatus::Confirmed),
            version: Set(src.version),
            // 跨周期同一性：继承源行 origin_id（链首继承）
            origin_id: Set(src.origin_id),
            baseline_id: Set(new_baseline_id),
            deleted_at: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(tx)
        .await?;

        // sources 随行复制（kind/quote/ref_id 原样，挂副本 id）
        let src_refs = requirement_source::Entity::find()
            .filter(requirement_source::Column::RequirementId.eq(src.id))
            .all(tx)
            .await?;
        for r in src_refs {
            requirement_source::ActiveModel {
                id: Set(next_id()),
                requirement_id: Set(copy.id),
                kind: Set(r.kind),
                ref_id: Set(r.ref_id),
                quote: Set(r.quote),
                created_at: Set(now),
            }
            .insert(tx)
            .await?;
        }
    }
    Ok(sources_rows.len() as u64)
}

/// 查询活跃基线（open）；无则 None
pub async fn active_baseline(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<Option<baseline::Model>, BaselineError> {
    Ok(baseline::Entity::find()
        .filter(baseline::Column::ProjectId.eq(project_id))
        .filter(baseline::Column::Status.eq(BaselineStatus::Open))
        .order_by_desc(baseline::Column::VersionNo)
        .one(db)
        .await?)
}

/// seal 阻断展示态（确认权交互的持久化推导源）：前端刷新/重连后由本函数重建
/// "定稿被拦下"提示卡——状态不落库，条件可推导（推导真源=库，与工具侧 NOTIFY
/// 事件共用同一判定语义，避免多套状态副本）。
///
/// 注意：卡片只服务 UnconfirmedItems 这条线（确认权在人）。审计 OpenGaps 是
/// 覆盖面问题（模型补条目/发问卷消化，ADR-015 原语义），不出此卡。
///
/// 判定（三者同时成立才 blocked）：
/// 1. 存在活跃 open 基线；
/// 2. 存在已提交（submitted）的 baseline_seal 定稿确认卷（= 用户已确认定稿
///    意图、模型侧 seal 已实际尝试过）；
/// 3. 完整性审计已 AllClosed 但仍有 drafted 条目（= seal 事务 UnconfirmedItems
///    拒绝路径）。OpenGaps / NoAudit 均不算阻断展示态。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SealBlockedStatus {
    pub blocked: bool,
    pub gap_count: i64,
    pub unconfirmed_count: i64,
}

impl SealBlockedStatus {
    fn clear() -> Self {
        Self {
            blocked: false,
            gap_count: 0,
            unconfirmed_count: 0,
        }
    }
}

pub async fn seal_blocked_status(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<SealBlockedStatus, BaselineError> {
    // 1. 活跃 open 基线
    let Some(b) = active_baseline(db, project_id).await? else {
        return Ok(SealBlockedStatus::clear());
    };
    // 2. 已提交的定稿确认卷（挂当前基线，最新一卷）
    use crate::shared::models::questionnaire_round::{
        Column as RoundColumn, Entity as RoundEntity, RoundPurpose, RoundStatus,
    };
    let confirmed = RoundEntity::find()
        .filter(RoundColumn::ProjectId.eq(project_id))
        .filter(RoundColumn::Purpose.eq(RoundPurpose::BaselineSeal))
        .filter(RoundColumn::Status.eq(RoundStatus::Submitted))
        .filter(RoundColumn::BaselineId.eq(b.id))
        .order_by_desc(RoundColumn::CreatedAt)
        .one(db)
        .await?;
    if confirmed.is_none() {
        return Ok(SealBlockedStatus::clear());
    }
    // 3. 门禁必须已全闭合（OpenGaps 是覆盖面问题，走审计缺口清单，不出确认卡）
    match crate::shared::audit_domain::gate_status(db, project_id, b.id).await? {
        crate::shared::audit_domain::GateStatus::AllClosed { .. } => {
            let unconfirmed = requirement::Entity::find()
                .filter(requirement::Column::ProjectId.eq(project_id))
                .filter(requirement::Column::BaselineId.eq(b.id))
                .filter(requirement::Column::DeletedAt.is_null())
                .filter(requirement::Column::Status.eq(RequirementStatus::Drafted))
                .count(db)
                .await? as i64;
            Ok(SealBlockedStatus {
                blocked: unconfirmed > 0,
                gap_count: 0,
                unconfirmed_count: unconfirmed,
            })
        }
        _ => Ok(SealBlockedStatus::clear()),
    }
}

/// 查询最新 sealed 基线（version_no 最大）；无 → None。
/// 原型生成触发端点缺省目标（ADR-021：原型登记目标必然是 sealed 基线）
pub async fn latest_sealed_baseline(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<Option<baseline::Model>, BaselineError> {
    Ok(baseline::Entity::find()
        .filter(baseline::Column::ProjectId.eq(project_id))
        .filter(baseline::Column::Status.eq(BaselineStatus::Sealed))
        .order_by_desc(baseline::Column::VersionNo)
        .one(db)
        .await?)
}

/// 查询最新基线（version_no 最大，不分状态）；无任何基线历史 → None。
/// 看板 Active 视图在周期定格后（无 open）取最新 sealed 周期展示条目。
pub async fn latest_baseline(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<Option<baseline::Model>, BaselineError> {
    Ok(baseline::Entity::find()
        .filter(baseline::Column::ProjectId.eq(project_id))
        .order_by_desc(baseline::Column::VersionNo)
        .one(db)
        .await?)
}

/// 未确认条目数（新口径：open 基线条目集内 status = drafted 的数量）。
/// 物化副本置 confirmed，不计入——"未动过的行不阻塞定稿"（ADR-011）；
/// 用户对副本的回退/修改才会把它变成待处理。无 open 基线 → 0。
pub async fn pending_count(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<i64, BaselineError> {
    let Some(open) = active_baseline(db, project_id).await? else {
        return Ok(0);
    };
    let count = requirement::Entity::find()
        .filter(requirement::Column::ProjectId.eq(project_id))
        .filter(requirement::Column::BaselineId.eq(open.id))
        .filter(requirement::Column::DeletedAt.is_null())
        .filter(requirement::Column::Status.eq(RequirementStatus::Drafted))
        .count(db)
        .await? as i64;
    Ok(count)
}

/// 定稿（唯一 seal 入口；同事务完成四件事）：
///   0. 完整性门禁（ADR-014）：active 审计全 closed 且无 open/asking 缺口才放行
///      （AuditGate 携缺口清单；守在条目闭合与产物守卫之前）
///   1. 校验：baseline 必须 open；open 基线内未删条目全部 confirmed
///      （出现 drafted → UnconfirmedItems；baselined 不会出现在 open 基线——
///      物化副本置 confirmed，闭合硬纪律 scope = open 基线条目集，§5 新红线）
///   2. 条目流转：confirmed 条目逐个经 state::transition（confirmed → baselined）更新
///   3. 快照冻结：open 基线内全部未删条目序列化 JSON（含 originId）→ snapshot；
///      与上一版 sealed 快照按 origin_id 匹配 diff → diff_from；status 置 sealed
pub async fn seal_baseline(
    db: &DatabaseConnection,
    project_id: i64,
    baseline_id: i64,
) -> Result<baseline::Model, BaselineError> {
    let tx = db.begin().await?;

    let baseline = baseline::Entity::find_by_id(baseline_id)
        .filter(baseline::Column::ProjectId.eq(project_id))
        .one(&tx)
        .await?
        .ok_or(BaselineError::NotFound)?;
    if baseline.status != BaselineStatus::Open {
        return Err(BaselineError::AlreadySealed);
    }

    // 完整性门禁兜底（ADR-014 双落点之执行侧，009）：守在 seal 事务内、先于条目闭合
    // 与产物守卫（错误顺序 = 审计门禁 → 条目闭合 → 产物齐全，越靠前越"上游"）。
    // 发起侧（ask_user）只挡模型出卷，绕过 agent 的直调路径由这里兜住
    match crate::shared::audit_domain::gate_status(&tx, project_id, baseline.id).await? {
        crate::shared::audit_domain::GateStatus::AllClosed { .. } => {}
        crate::shared::audit_domain::GateStatus::OpenGaps {
            gaps, closed_count, ..
        } => {
            // 缺口为空但维度未全闭合是审计过期的典型形态（旧口径文案"尚有 0 个
            // 未闭合缺口"自相矛盾且零可行动信息），单独成文
            let detail = if gaps.is_empty() {
                format!(
                    "完整性审计未全闭合（{closed_count}/7 维 closed）且无未闭合缺口，\
                     请补充条目覆盖未闭合维度"
                )
            } else {
                format!(
                    "存在 {} 个未闭合缺口：\n{}",
                    gaps.len(),
                    crate::shared::audit_domain::render_gap_list(&gaps)
                )
            };
            return Err(BaselineError::AuditGate(detail));
        }
        crate::shared::audit_domain::GateStatus::NoAudit => {
            return Err(BaselineError::AuditGate(
                "当前基线尚无完整性审计记录".to_string(),
            ));
        }
    }

    // open 基线条目集（物化模型下条目挂基线，scope = baseline_id 精确圈定；
    // 基线的语义是"全部需求的划线时刻"，增量差异由 baseline_items 承载）
    let reqs = requirement::Entity::find()
        .filter(requirement::Column::ProjectId.eq(project_id))
        .filter(requirement::Column::BaselineId.eq(baseline.id))
        .filter(requirement::Column::DeletedAt.is_null())
        .order_by_asc(requirement::Column::CreatedAt)
        .all(&tx)
        .await?;
    let unconfirmed = reqs
        .iter()
        .filter(|r| r.status == RequirementStatus::Drafted)
        .count() as i64;
    if unconfirmed > 0 {
        return Err(BaselineError::UnconfirmedItems(unconfirmed));
    }

    // 产物闭合守卫（domain-extra-rule §5，ADR-012 修订）：open 基线本周期登记齐
    // 全部产物类型才放行。scope = 本基线登记行（登记行天然挂基线，"每周期重新登记、
    // 不继承上一周期"由查询条件结构性保证）；缺类拒绝时事务回滚，基线保持 open
    // （无部分生效）。枚举全集遍历用既有 EnumIter——产物类型扩充时守卫自动跟随；
    // prototype 不纳入守卫口径（sealed 后派生产物，ADR-021，domain-extra-rule §5）
    let registered: HashSet<ArtifactType> = artifact::Entity::find()
        .filter(artifact::Column::BaselineId.eq(baseline.id))
        .all(&tx)
        .await?
        .into_iter()
        .map(|a| a.artifact_type)
        .collect();
    let missing: Vec<ArtifactType> = ArtifactType::iter()
        .filter(|t| !matches!(t, ArtifactType::Prototype))
        .filter(|t| !registered.contains(t))
        .collect();
    if !missing.is_empty() {
        return Err(BaselineError::MissingArtifacts(missing));
    }

    // 条目流转：confirmed → baselined（唯一入口 state::transition，红线 §4）。
    // settled 保存流转后的终态，快照必须冻结流转后的状态
    let now = now_millis();
    let mut settled: Vec<requirement::Model> = Vec::with_capacity(reqs.len());
    for r in &reqs {
        let next = state::transition(r, RequirementStatus::Baselined)?;
        requirement::ActiveModel {
            id: Set(next.id),
            status: Set(next.status.clone()),
            updated_at: Set(now),
            ..Default::default()
        }
        .update(&tx)
        .await?;
        settled.push(next);
    }

    // 快照冻结 + 与上一版 sealed 快照按 origin_id 匹配 diff
    let entries: Vec<Value> = settled.iter().map(snapshot_entry).collect();
    let snapshot = Value::Array(entries.clone());
    let prev = baseline::Entity::find()
        .filter(baseline::Column::ProjectId.eq(project_id))
        .filter(baseline::Column::Status.eq(BaselineStatus::Sealed))
        .filter(baseline::Column::Id.ne(baseline.id))
        .order_by_desc(baseline::Column::VersionNo)
        .one(&tx)
        .await?;
    let diff_from = prev.and_then(|p| {
        p.snapshot
            .as_array()
            .map(|old| diff_snapshots(old, &entries))
    });

    let sealed = BaselineActive {
        id: Set(baseline.id),
        snapshot: Set(snapshot),
        diff_from: Set(diff_from),
        status: Set(BaselineStatus::Sealed),
        ..Default::default()
    }
    .update(&tx)
    .await?;
    tx.commit().await?;

    tracing::info!(
        project_id,
        baseline_id = sealed.id,
        version_no = sealed.version_no,
        "基线已定稿"
    );
    // 事件通知 best-effort：seal 事务已提交（定稿已生效），通知失败不应把成功语义
    // 反转为错误（否则 submit 侧会误回 409"定稿失败"）；SSE 丢失由前端刷新兜底
    if let Err(e) = notify_event(
        db,
        &RunEvent {
            project_id,
            kind: EV_BASELINE_SEALED.to_string(),
            payload: json!({
                "baselineId": sealed.id,
                "versionNo": sealed.version_no,
                "sealedAt": now_millis(),
            }),
        },
    )
    .await
    {
        tracing::warn!(project_id, baseline_id = sealed.id, error = %e, "EV_BASELINE_SEALED 通知失败（seal 已生效）");
    }
    Ok(sealed)
}

/// 列表（version_no 降序）+ 每条带 items 与 pendingCount（未 confirmed 计数，现算）
pub async fn list_with_progress(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<Vec<BaselineOut>, BaselineError> {
    let rows = baseline::Entity::find()
        .filter(baseline::Column::ProjectId.eq(project_id))
        .order_by_desc(baseline::Column::VersionNo)
        .all(db)
        .await?;
    let items = baseline_item::Entity::find()
        .filter(baseline_item::Column::ProjectId.eq(project_id))
        .order_by_asc(baseline_item::Column::CreatedAt)
        .all(db)
        .await?;
    let pending = pending_count(db, project_id).await?;
    Ok(rows
        .iter()
        .map(|b| to_baseline_out(b, &items, pending))
        .collect())
}

/// 单条详情（含 items 与进度）；不存在或跨项目 → None
pub async fn get_with_progress(
    db: &impl ConnectionTrait,
    project_id: i64,
    baseline_id: i64,
) -> Result<Option<BaselineOut>, BaselineError> {
    let Some(b) = baseline::Entity::find_by_id(baseline_id)
        .filter(baseline::Column::ProjectId.eq(project_id))
        .one(db)
        .await?
    else {
        return Ok(None);
    };
    let items = baseline_item::Entity::find()
        .filter(baseline_item::Column::BaselineId.eq(b.id))
        .order_by_asc(baseline_item::Column::CreatedAt)
        .all(db)
        .await?;
    let pending = pending_count(db, project_id).await?;
    Ok(Some(to_baseline_out(&b, &items, pending)))
}

/// 变更登记写入口（供 requirement_domain 调用；不对外暴露给 agent/gateway）。
/// 泛型 ConnectionTrait：write_requirement 在条目写的同事务内传入 tx。
pub(crate) async fn insert_item(
    db: &impl ConnectionTrait,
    project_id: i64,
    baseline_id: i64,
    requirement_id: i64,
    op: ChangeOp,
    rationale: &str,
    before_version: Option<i32>,
) -> Result<(), BaselineError> {
    ItemActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        baseline_id: Set(baseline_id),
        requirement_id: Set(requirement_id),
        operation: Set(op),
        rationale: Set(rationale.to_string()),
        before_version: Set(before_version),
        created_at: Set(now_millis()),
    }
    .insert(db)
    .await?;
    Ok(())
}

/// 实体 + 登记明细 → DTO（items 按所属基线过滤，created_at 升序）
fn to_baseline_out(
    b: &baseline::Model,
    all_items: &[baseline_item::Model],
    pending: i64,
) -> BaselineOut {
    BaselineOut {
        id: b.id,
        project_id: b.project_id,
        version_no: b.version_no,
        status: b.status.as_str().to_string(),
        snapshot: b.snapshot.clone(),
        diff_from: b.diff_from.clone(),
        items: all_items
            .iter()
            .filter(|i| i.baseline_id == b.id)
            .map(|i| BaselineItemOut {
                id: i.id,
                requirement_id: i.requirement_id,
                operation: i.operation.as_str().to_string(),
                rationale: i.rationale.clone(),
                before_version: i.before_version,
                created_at: i.created_at,
            })
            .collect(),
        pending_count: pending,
        created_at: b.created_at,
    }
}

/// 快照条目（seal 事务内冻结；origin_id 注入供跨基线 diff 按"同一需求"匹配，
/// ADR-011 B4：行级冻结后快照严格可现算，但保留它 seal 成本仅一行 JSON，diff UI 兼容现状）
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotEntry {
    pub id: i64,
    pub origin_id: i64,
    pub title: String,
    pub story: String,
    pub acceptance_criteria: Value,
    pub version: i32,
}

/// 条目实体 → 快照元素（camelCase，与前端消费口径一致）
fn snapshot_entry(m: &requirement::Model) -> Value {
    serde_json::to_value(SnapshotEntry {
        id: m.id,
        origin_id: m.origin_id,
        title: m.title.clone(),
        story: m.story.clone(),
        acceptance_criteria: m.acceptance_criteria.clone(),
        version: m.version,
    })
    .unwrap_or(Value::Null)
}

/// 快照 diff（按 origin_id 对齐——跨周期同一性：added = 新 origin_id；
/// removed = 旧有新无（retire 不复制所致）；updated = origin 同但内容/version 变。
/// 比对内容时剔除行 id：物化副本换了物理行（新 id），同 origin 内容未变不算 updated）
fn diff_snapshots(old: &[Value], new: &[Value]) -> Value {
    let key = |v: &Value| v.get("originId").cloned().unwrap_or(Value::Null);
    let content = |v: &Value| {
        let mut c = v.clone();
        if let Some(obj) = c.as_object_mut() {
            obj.remove("id");
        }
        c
    };
    let old_map: std::collections::HashMap<Value, &Value> =
        old.iter().map(|v| (key(v), v)).collect();
    let new_map: std::collections::HashMap<Value, &Value> =
        new.iter().map(|v| (key(v), v)).collect();
    let added: Vec<Value> = new
        .iter()
        .filter(|v| !old_map.contains_key(&key(v)))
        .cloned()
        .collect();
    let removed: Vec<Value> = old
        .iter()
        .filter(|v| !new_map.contains_key(&key(v)))
        .cloned()
        .collect();
    let updated: Vec<Value> = old
        .iter()
        .filter_map(|o| {
            let k = key(o);
            let n = new_map.get(&k)?;
            if content(n) == content(o) {
                return None;
            }
            Some(json!({ "from": o, "to": n }))
        })
        .collect();
    json!({ "added": added, "removed": removed, "updated": updated })
}
