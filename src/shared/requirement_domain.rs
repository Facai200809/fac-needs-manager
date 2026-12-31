//! 需求条目写唯一入口（ADR-011 条目只读守卫 / ADR-013 写入自动登记 / ADR-004 修订用户操作）
//!
//! Agent 通道：Add/Modify/Retire 三操作共用守卫链（单一活跃基线 → 溯源强制 →
//! 目标 scope），写入与变更登记（baseline_domain::insert_item）同事务提交。
//! 用户通道：user_confirm / user_rollback / user_retire 是豁免 sources 的唯一
//! 通道（确认权在人，domain-extra-rule §5）——不通过给 write_requirement 加
//! "可选 sources" 参数实现豁免（那会 weaken Agent 通道的溯源强制），独立入口 +
//! 共享内部事务逻辑，豁免面最小且静态可见。
//! requirement_sources 直写收拢在本模块（唯一写点）。

use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
    TransactionTrait,
};
use serde_json::Value;

use crate::shared::baseline_domain::{self, BaselineError};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::baseline::Model as BaselineModel;
use crate::shared::models::baseline_item::{self, ChangeOp};
use crate::shared::models::requirement::{self, RequirementStatus};
use crate::shared::models::requirement_source::{self, ActiveModel as SourceActive, SourceKind};
use crate::shared::schema::api::RequirementOut;
use crate::shared::state;

/// 条目写领域错误
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("当前无进行中的基线（open），需求条目只读；请先开新变更周期（baseline_create）")]
    NoOpenBaseline,
    #[error("条目 {0} 不存在或已停用")]
    NotFound(i64),
    #[error(transparent)]
    Baseline(#[from] BaselineError),
    #[error(transparent)]
    State(#[from] state::StateError),
    #[error("溯源缺失：变更必须携带客户原话来源（sources 非空）且写明变更缘由（rationale）")]
    MissingSource,
    #[error(transparent)]
    Db(#[from] sea_orm::DbErr),
}

/// 用户侧操作领域错误（confirm/rollback/retire 独立守卫，409/404/400 各自精确）
#[derive(Debug, thiserror::Error)]
pub enum UserOpError {
    #[error("当前无进行中的基线（open），需求条目只读；请先开新变更周期")]
    NoOpenBaseline,
    #[error("条目 {0} 不存在或已停用")]
    NotFound(i64),
    #[error("条目尚未确认，无法回退")]
    NotConfirmed,
    #[error("废弃理由必填")]
    RationaleRequired,
    #[error(transparent)]
    Baseline(#[from] BaselineError),
    #[error(transparent)]
    State(#[from] state::StateError),
    #[error(transparent)]
    Db(#[from] sea_orm::DbErr),
}

/// 溯源引用（客户原话 / 附件 / 解析产物 / 问卷答案）
#[derive(Clone, Debug)]
pub struct SourceRef {
    pub kind: SourceKind,
    pub ref_id: i64,
    pub quote: Option<String>,
}

/// 条目内容载荷（Add/Modify 必填，Retire 忽略）
#[derive(Clone, Debug)]
pub struct RequirementPayload {
    pub title: String,
    /// 用户故事（作为/想要/以便）
    pub story: String,
    /// Gherkin 验收标准数组
    pub acceptance_criteria: Value,
    /// 变更缘由（写入 baseline_items.rationale）
    pub rationale: String,
    /// 强制非空（MissingSource）
    pub sources: Vec<SourceRef>,
}

/// 写操作
#[derive(Clone, Debug)]
pub enum WriteOp {
    Add,
    Modify { requirement_id: i64 },
    Retire { requirement_id: i64 },
}

/// 写结果：条目终态 + 变更登记行
#[derive(Debug)]
pub struct WriteOutcome {
    pub requirement: requirement::Model,
    pub item: baseline_item::Model,
}

/// 看板列表视图（gateway 消费，ADR-004 修订）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequirementView {
    /// 看板三列：active（或最新）基线内未删条目
    Active,
    /// 已废弃筛选：全项目未删视图下的 retired 行（deleted_at 非空，按 updated_at 降序；
    /// 不做基线过滤——废弃行留在原基线，跨周期对账"这条为什么没了"需要全量视野）
    Retired,
}

/// 唯一写入口（Agent 通道；Add/Modify/Retire 同事务）：
///   守卫链：
///     1. baseline_domain::active_baseline → None 则 NoOpenBaseline（条目只读守卫，
///        先挡面后挡点，错误信息直接指导模型下一步）
///     2. sources 非空且 rationale 非空（MissingSource，fail-fast 避免追溯链残缺）
///     3. 条目级守卫：Modify/Retire 目标必须存在未删 且 baseline_id == active.id
///        （baselined 行物理上属于 sealed 基线，scope 守卫让它连操作面都没有——
///        终态禁写的第一道防线；transition 校验是第二道，NotFound 挡下）
///   操作语义（物化模型，ADR-011）：
///     Add    → 插入 requirements(status=drafted, version=1, baseline_id=active,
///              origin_id=自身 id 新链首) + 写 sources
///     Modify → 经 state::transition 置 drafted（confirmed 重开跳版本；drafted 原态）
///              后重写内容
///     Retire → deleted_at = now（软删，不扩状态机）
///   自动登记：baseline_domain::insert_item（modify/retire 记 before_version）
pub async fn write_requirement(
    db: &DatabaseConnection,
    project_id: i64,
    op: WriteOp,
    payload: RequirementPayload,
) -> Result<WriteOutcome, WriteError> {
    // 守卫 1：条目只读守卫（最外层）
    let active = baseline_domain::active_baseline(db, project_id)
        .await?
        .ok_or(WriteError::NoOpenBaseline)?;
    // 守卫 2：溯源强制（Agent 通道不可豁免）
    if payload.sources.is_empty() || payload.rationale.trim().is_empty() {
        return Err(WriteError::MissingSource);
    }

    let now = now_millis();
    let tx = db.begin().await?;

    let (requirement, op_enum, before_version) = match op {
        WriteOp::Add => {
            // origin_id = 自身 id（新链首）：id 生成先于 insert，直接同值落列
            let id = next_id();
            let model = requirement::ActiveModel {
                id: Set(id),
                project_id: Set(project_id),
                title: Set(payload.title),
                story: Set(payload.story),
                acceptance_criteria: Set(payload.acceptance_criteria),
                // 初始态 drafted：结构化产出已成形，待用户确认
                status: Set(RequirementStatus::Drafted),
                version: Set(1),
                // 物化模型：条目挂 open 基线
                baseline_id: Set(active.id),
                origin_id: Set(id),
                deleted_at: Set(None),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&tx)
            .await?;
            (model, ChangeOp::Add, None)
        }
        WriteOp::Modify { requirement_id } => {
            // 守卫 3：目标存在未删且属 active 基线（baselined 行 → NotFound）
            let model = find_alive_in_scope(&tx, project_id, requirement_id, active.id).await?;
            let before_version = Some(model.version);
            // 经统一入口流转：confirmed → drafted 跳版本；drafted 原态更新不跳版本
            let next = state::transition(&model, RequirementStatus::Drafted)?;
            let updated = requirement::ActiveModel {
                id: Set(next.id),
                title: Set(payload.title),
                story: Set(payload.story),
                acceptance_criteria: Set(payload.acceptance_criteria),
                status: Set(next.status),
                version: Set(next.version),
                updated_at: Set(now),
                ..Default::default()
            }
            .update(&tx)
            .await?;
            (updated, ChangeOp::Modify, before_version)
        }
        WriteOp::Retire { requirement_id } => {
            let retired = retire_in_tx(
                &tx,
                project_id,
                requirement_id,
                active.id,
                &payload.rationale,
            )
            .await?;
            let before_version = Some(retired.version);
            (retired, ChangeOp::Retire, before_version)
        }
    };

    // 溯源直写（本模块是 requirement_sources 唯一写点）
    for s in &payload.sources {
        SourceActive {
            id: Set(next_id()),
            requirement_id: Set(requirement.id),
            kind: Set(s.kind.clone()),
            ref_id: Set(s.ref_id),
            quote: Set(s.quote.clone()),
            created_at: Set(now),
        }
        .insert(&tx)
        .await?;
    }

    let op_label = op_enum.as_str();
    // 自动登记（同事务；写入与登记不一致在结构上不可能）
    baseline_domain::insert_item(
        &tx,
        project_id,
        active.id,
        requirement.id,
        op_enum,
        &payload.rationale,
        before_version,
    )
    .await?;
    tx.commit().await?;

    let item = baseline_item::Entity::find()
        .filter(baseline_item::Column::BaselineId.eq(active.id))
        .filter(baseline_item::Column::RequirementId.eq(requirement.id))
        .order_by_desc(baseline_item::Column::Id)
        .one(db)
        .await?
        .ok_or_else(|| sea_orm::DbErr::Custom("变更登记行缺失".to_string()))?;

    tracing::info!(
        project_id,
        requirement_id = requirement.id,
        baseline_id = active.id,
        op = op_label,
        "需求条目写操作已登记"
    );
    Ok(WriteOutcome { requirement, item })
}

/// retire 事务段错误（write/user 双通道共享，各自映射到通道错误类型）
#[derive(Debug, thiserror::Error)]
pub enum RetireError {
    #[error("条目 {0} 不存在或已停用")]
    NotFound(i64),
    #[error(transparent)]
    Baseline(#[from] BaselineError),
    #[error(transparent)]
    State(#[from] state::StateError),
    #[error(transparent)]
    Db(#[from] sea_orm::DbErr),
}

impl From<RetireError> for WriteError {
    fn from(e: RetireError) -> Self {
        match e {
            RetireError::NotFound(id) => WriteError::NotFound(id),
            RetireError::Baseline(b) => WriteError::Baseline(b),
            RetireError::State(s) => WriteError::State(s),
            RetireError::Db(d) => WriteError::Db(d),
        }
    }
}

impl From<RetireError> for UserOpError {
    fn from(e: RetireError) -> Self {
        match e {
            RetireError::NotFound(id) => UserOpError::NotFound(id),
            RetireError::Baseline(b) => UserOpError::Baseline(b),
            RetireError::State(s) => UserOpError::State(s),
            RetireError::Db(d) => UserOpError::Db(d),
        }
    }
}

/// 软删登记事务段（write_requirement 的 Retire 分支与 user_retire 共享：
/// 目标 scope 校验 + deleted_at 置位；变更登记由本函数同事务落）
async fn retire_in_tx(
    tx: &impl sea_orm::ConnectionTrait,
    project_id: i64,
    requirement_id: i64,
    baseline_id: i64,
    rationale: &str,
) -> Result<requirement::Model, RetireError> {
    let model = requirement::Entity::find_by_id(requirement_id)
        .filter(requirement::Column::ProjectId.eq(project_id))
        .filter(requirement::Column::DeletedAt.is_null())
        .filter(requirement::Column::BaselineId.eq(baseline_id))
        .one(tx)
        .await?
        .ok_or(RetireError::NotFound(requirement_id))?;
    let now = now_millis();
    // 软删 + 变更登记（不扩状态机，状态机保持 ADR-004 语义纯净）
    let retired = requirement::ActiveModel {
        id: Set(model.id),
        deleted_at: Set(Some(now)),
        updated_at: Set(now),
        ..Default::default()
    }
    .update(tx)
    .await?;
    baseline_domain::insert_item(
        tx,
        project_id,
        baseline_id,
        model.id,
        ChangeOp::Retire,
        rationale,
        Some(model.version),
    )
    .await?;
    Ok(retired)
}

/// 用户确认（确认权在人，domain-extra-rule §5；豁免 sources 的通道之一）：
/// 守卫 = active 基线存在 + 条目存在未删且属 active 基线；transition → Confirmed
/// （已 confirmed 经幂等放行原样返回，前端双击/竞态无副作用）。
/// 不落 baseline_items：确认是状态拍板不是内容变更，登记会产生
/// "无内容差异的 modify 行"，污染 diff 与变更缘由。
pub async fn user_confirm(
    db: &DatabaseConnection,
    project_id: i64,
    requirement_id: i64,
) -> Result<requirement::Model, UserOpError> {
    let active = guard_user_scope(db, project_id, requirement_id).await?;
    let next = state::transition(&active, RequirementStatus::Confirmed)?;
    if next.status == active.status && next.version == active.version {
        return Ok(next);
    }
    let updated = requirement::ActiveModel {
        id: Set(next.id),
        status: Set(next.status),
        updated_at: Set(now_millis()),
        ..Default::default()
    }
    .update(db)
    .await?;
    tracing::info!(
        project_id,
        requirement_id,
        baseline_id = active.baseline_id,
        "条目已确认"
    );
    Ok(updated)
}

/// 用户回退：confirmed → drafted（version + 1，内容未变；登记留给后续 Agent Modify
/// 避免双登记）；drafted → NotConfirmed（409 语义）。
pub async fn user_rollback(
    db: &DatabaseConnection,
    project_id: i64,
    requirement_id: i64,
) -> Result<requirement::Model, UserOpError> {
    let active = guard_user_scope(db, project_id, requirement_id).await?;
    if active.status != RequirementStatus::Confirmed {
        return Err(UserOpError::NotConfirmed);
    }
    let next = state::transition(&active, RequirementStatus::Drafted)?;
    let updated = requirement::ActiveModel {
        id: Set(next.id),
        status: Set(next.status),
        version: Set(next.version),
        updated_at: Set(now_millis()),
        ..Default::default()
    }
    .update(db)
    .await?;
    tracing::info!(
        project_id,
        requirement_id,
        baseline_id = active.baseline_id,
        "条目已回退待确认"
    );
    Ok(updated)
}

/// 用户废弃：rationale 必填（人话理由即变更缘由，直接落 baseline_items.rationale，
/// 契约不新增字段）；豁免 sources 校验（用户通道），内部与 write_requirement 的
/// Retire 分支共享事务与登记逻辑。
pub async fn user_retire(
    db: &DatabaseConnection,
    project_id: i64,
    requirement_id: i64,
    rationale: String,
) -> Result<WriteOutcome, UserOpError> {
    if rationale.trim().is_empty() {
        return Err(UserOpError::RationaleRequired);
    }
    let active = baseline_domain::active_baseline(db, project_id)
        .await?
        .ok_or(UserOpError::NoOpenBaseline)?;

    let tx = db.begin().await?;
    let retired = retire_in_tx(&tx, project_id, requirement_id, active.id, &rationale).await?;
    tx.commit().await?;

    let item = baseline_item::Entity::find()
        .filter(baseline_item::Column::BaselineId.eq(active.id))
        .filter(baseline_item::Column::RequirementId.eq(requirement_id))
        .order_by_desc(baseline_item::Column::Id)
        .one(db)
        .await?
        .ok_or_else(|| sea_orm::DbErr::Custom("变更登记行缺失".to_string()))?;

    tracing::info!(
        project_id,
        requirement_id,
        baseline_id = active.id,
        "条目已废弃"
    );
    Ok(WriteOutcome {
        requirement: retired,
        item,
    })
}

/// 用户操作公共守卫：active 基线存在（NoOpenBaseline）+ 条目存在未删且属
/// active 基线（NotFound）；返回条目当前态
async fn guard_user_scope(
    db: &DatabaseConnection,
    project_id: i64,
    requirement_id: i64,
) -> Result<requirement::Model, UserOpError> {
    let active = baseline_domain::active_baseline(db, project_id)
        .await?
        .ok_or(UserOpError::NoOpenBaseline)?;
    let req = requirement::Entity::find_by_id(requirement_id)
        .filter(requirement::Column::ProjectId.eq(project_id))
        .filter(requirement::Column::DeletedAt.is_null())
        .filter(requirement::Column::BaselineId.eq(active.id))
        .one(db)
        .await?
        .ok_or(UserOpError::NotFound(requirement_id))?;
    Ok(req)
}

/// 只读查询（agent requirement_query 工具内核）：active（或最新）基线条目集，
/// 可按状态过滤；已删条目不出现（retire 软删条目不可见）
pub async fn list_active_requirements(
    db: &DatabaseConnection,
    project_id: i64,
    status: Option<RequirementStatus>,
) -> Result<Vec<requirement::Model>, WriteError> {
    let scope = active_scope_baseline(db, project_id).await?;
    let mut query = requirement::Entity::find()
        .filter(requirement::Column::ProjectId.eq(project_id))
        .filter(requirement::Column::DeletedAt.is_null())
        .order_by_asc(requirement::Column::CreatedAt);
    match scope {
        Some(b) => query = query.filter(requirement::Column::BaselineId.eq(b.id)),
        // 无任何基线历史（项目刚建未挂接兜底）→ 空集
        None => return Ok(Vec::new()),
    }
    if let Some(s) = status {
        query = query.filter(requirement::Column::Status.eq(s));
    }
    Ok(query.all(db).await?)
}

/// 看板列表（gateway 消费）：Active = active（或最新）基线内未删条目，
/// 可指定 baseline_id 圈定任意周期条目集（看板按基线切换，服务端过滤；
/// 跨项目 id 经 project_id 过滤天然空集）；
/// Retired = 全项目已删行（updated_at 降序，无基线过滤）
pub async fn list_requirements(
    db: &DatabaseConnection,
    project_id: i64,
    view: RequirementView,
    baseline_id: Option<i64>,
) -> Result<Vec<RequirementOut>, WriteError> {
    let rows = match view {
        RequirementView::Active => match baseline_id {
            Some(bid) => {
                requirement::Entity::find()
                    .filter(requirement::Column::ProjectId.eq(project_id))
                    .filter(requirement::Column::BaselineId.eq(bid))
                    .filter(requirement::Column::DeletedAt.is_null())
                    .order_by_asc(requirement::Column::CreatedAt)
                    .all(db)
                    .await?
            }
            None => list_active_requirements(db, project_id, None).await?,
        },
        RequirementView::Retired => {
            requirement::Entity::find()
                .filter(requirement::Column::ProjectId.eq(project_id))
                .filter(requirement::Column::DeletedAt.is_not_null())
                .order_by_desc(requirement::Column::UpdatedAt)
                .all(db)
                .await?
        }
    };
    Ok(rows.iter().map(requirement_out).collect())
}

/// active（或最新）基线：open 优先，无 open（已 seal 未开新周期）取最新周期
/// ——看板在周期定格后仍能展示该周期条目（全为 baselined）
async fn active_scope_baseline(
    db: &DatabaseConnection,
    project_id: i64,
) -> Result<Option<BaselineModel>, WriteError> {
    let open = baseline_domain::active_baseline(db, project_id).await?;
    if open.is_some() {
        return Ok(open);
    }
    let latest = baseline_domain::latest_baseline(db, project_id).await?;
    Ok(latest)
}

/// 只读查询：单条详情含 sources（过滤已删）；不存在 → NotFound
pub async fn get_requirement(
    db: &DatabaseConnection,
    project_id: i64,
    requirement_id: i64,
) -> Result<(requirement::Model, Vec<requirement_source::Model>), WriteError> {
    let req = requirement::Entity::find_by_id(requirement_id)
        .filter(requirement::Column::ProjectId.eq(project_id))
        .filter(requirement::Column::DeletedAt.is_null())
        .one(db)
        .await?
        .ok_or(WriteError::NotFound(requirement_id))?;
    let sources = requirement_source::Entity::find()
        .filter(requirement_source::Column::RequirementId.eq(requirement_id))
        .order_by_asc(requirement_source::Column::CreatedAt)
        .all(db)
        .await?;
    Ok((req, sources))
}

/// 事务内按 id 取存活且属指定基线的条目；不存在/越 scope → NotFound
async fn find_alive_in_scope(
    tx: &impl sea_orm::ConnectionTrait,
    project_id: i64,
    requirement_id: i64,
    baseline_id: i64,
) -> Result<requirement::Model, WriteError> {
    requirement::Entity::find_by_id(requirement_id)
        .filter(requirement::Column::ProjectId.eq(project_id))
        .filter(requirement::Column::DeletedAt.is_null())
        .filter(requirement::Column::BaselineId.eq(baseline_id))
        .one(tx)
        .await?
        .ok_or(WriteError::NotFound(requirement_id))
}

/// 实体 → 出参 DTO（camelCase；gateway 与领域列表共用，单一转换点）
pub fn requirement_out(m: &requirement::Model) -> RequirementOut {
    RequirementOut {
        id: m.id,
        project_id: m.project_id,
        title: m.title.clone(),
        story: m.story.clone(),
        acceptance_criteria: m.acceptance_criteria.clone(),
        status: m.status.as_str().to_string(),
        version: m.version,
        baseline_id: m.baseline_id,
        origin_id: m.origin_id,
        created_at: m.created_at,
        updated_at: m.updated_at,
    }
}
