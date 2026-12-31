//! audits API：完整性审计读侧（列表/详情）+ 窗口②缺口驳回闭合（ADR-014，009）
//!
//! 读侧全走 audit_domain（parse / 维度名映射单点）；列表含 replaced 历史
//! （审计演化可追溯，ADR-015"审计记录是溯源资产"）。驳回即 close_gap——
//! 不引入独立"驳回"状态，note 即依据原文；close 后 gate 下次定稿判定生效。

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder};

use crate::gateway::AppState;
use crate::shared::audit_domain::{self, DimensionAudit};
use crate::shared::models::completeness_audit::{self, Entity as AuditEntity, Model as AuditModel};
use crate::shared::models::gap_item::{
    self, Entity as GapEntity, Model as GapModel, STATUS_CLOSED,
};
use crate::shared::schema::api::{AuditDto, CloseGapIn, DimensionAuditDto, GapDto};

/// GET /api/projects/{id}/audits：审计列表（含 replaced 历史，created_at 降序）
pub async fn list_audits(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<Vec<AuditDto>>, (StatusCode, String)> {
    ensure_project(&state, project_id).await?;
    let audits = AuditEntity::find()
        .filter(completeness_audit::Column::ProjectId.eq(project_id))
        .order_by_desc(completeness_audit::Column::CreatedAt)
        .order_by_desc(completeness_audit::Column::Id)
        .all(&state.db)
        .await
        .map_err(internal_error)?;
    let mut out = Vec::with_capacity(audits.len());
    for a in &audits {
        out.push(assemble_audit(&state.db, a).await?);
    }
    Ok(Json(out))
}

/// GET /api/projects/{id}/audits/{aid}：审计详情；不存在或跨项目 → 404
pub async fn get_audit(
    State(state): State<AppState>,
    Path((project_id, audit_id)): Path<(i64, i64)>,
) -> Result<Json<AuditDto>, (StatusCode, String)> {
    ensure_project(&state, project_id).await?;
    let audit = AuditEntity::find_by_id(audit_id)
        .filter(completeness_audit::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("审计记录 {audit_id} 不存在")))?;
    Ok(Json(assemble_audit(&state.db, &audit).await?))
}

/// POST /api/projects/{id}/gaps/{gap_id}/close：窗口②驳回闭合（body {note}）
///
/// note 必填非空（驳回必须带依据，ADR-014）；缺口跨项目不可见 → 404；
/// 已 closed → 幂等返回 200（不覆写既有依据）。close 后 gate_status 随之变化
/// （下次 ask_user 出卷 / seal 判定生效），v1 不扩 SSE 面，前端拉取刷新。
pub async fn close_gap(
    State(state): State<AppState>,
    Path((project_id, gap_id)): Path<(i64, i64)>,
    Json(input): Json<CloseGapIn>,
) -> Result<Json<GapDto>, (StatusCode, String)> {
    ensure_project(&state, project_id).await?;
    if input.note.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "驳回依据（note）必填非空".to_string(),
        ));
    }
    let gap = GapEntity::find_by_id(gap_id)
        .filter(gap_item::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("缺口 {gap_id} 不存在")))?;
    if gap.status != STATUS_CLOSED {
        audit_domain::close_gap(&state.db, gap.id, input.note.trim())
            .await
            .map_err(internal_error)?;
        tracing::info!(project_id, gap_id = gap.id, "窗口②缺口已带依据闭合");
    }
    // 幂等路径：closed 行原样返回（不覆写依据原文）
    let fresh = GapEntity::find_by_id(gap.id)
        .one(&state.db)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("缺口 {gap_id} 不存在")))?;
    Ok(Json(to_gap_dto(&fresh)))
}

// ── 内部辅助 ──

/// 审计行 → DTO：dimensions JSON 解析 + 维度名映射 + 缺口行联查。
/// 缺口行 scope = 项目 + 该审计基线（与缺口生命周期一致）；JSON 缺口按
/// (dimension, description) 对行（优先本审计产生的行），保证 id/status/closeNote
/// 取真实行数据（窗口②驳回按行 id 定位）。孤立 JSON 缺口（无对应行）跳过——
/// 正常对账下不存在，兜底不造假 id。
async fn assemble_audit(
    db: &DatabaseConnection,
    audit: &AuditModel,
) -> Result<AuditDto, (StatusCode, String)> {
    let dims: Vec<DimensionAudit> =
        audit_domain::parse_audit_json(&audit.dimensions).map_err(internal_error)?;
    let mut q = GapEntity::find()
        .filter(gap_item::Column::ProjectId.eq(audit.project_id))
        .to_owned();
    if let Some(bid) = audit.baseline_id {
        q = q.filter(gap_item::Column::BaselineId.eq(bid));
    } else {
        q = q.filter(gap_item::Column::BaselineId.is_null());
    }
    let gap_rows = q.all(db).await.map_err(internal_error)?;

    let dimensions = dims
        .iter()
        .map(|d| {
            let name = audit_domain::AUDIT_DIMENSIONS
                .iter()
                .find(|(k, _, _)| *k == d.key)
                .map(|(_, n, _)| *n)
                .unwrap_or(d.key)
                .to_string();
            let gaps: Vec<GapDto> = d
                .gaps
                .iter()
                .filter_map(|draft| {
                    // 行匹配：优先本审计产生的行（同缺口多审计重建时取本审计行），
                    // 其次沿用仍在途的旧行（继承 open 缺口）
                    let matched = gap_rows
                        .iter()
                        .find(|g| {
                            g.audit_id == audit.id
                                && g.dimension == d.key
                                && g.description == draft.description
                        })
                        .or_else(|| {
                            gap_rows.iter().find(|g| {
                                g.dimension == d.key && g.description == draft.description
                            })
                        });
                    matched.map(to_gap_dto)
                })
                .collect();
            DimensionAuditDto {
                key: d.key.to_string(),
                name,
                status: d.status.as_str().to_string(),
                evidence_ids: d.evidence_ids.clone(),
                gaps,
            }
        })
        .collect();

    Ok(AuditDto {
        id: audit.id,
        baseline_id: audit.baseline_id,
        batch: audit.batch,
        turn: audit.turn,
        closed_count: audit.closed_count,
        dimensions,
        summary: audit.summary.clone(),
        status: audit.status.clone(),
        created_at: audit.created_at,
    })
}

/// 缺口行 → DTO
fn to_gap_dto(g: &GapModel) -> GapDto {
    GapDto {
        id: g.id,
        dimension: g.dimension.clone(),
        description: g.description.clone(),
        suggestion: g.suggestion.clone(),
        status: g.status.clone(),
        close_note: g.close_note.clone(),
    }
}

/// 确认项目存在
async fn ensure_project(state: &AppState, project_id: i64) -> Result<(), (StatusCode, String)> {
    crate::shared::models::project::Entity::find_by_id(project_id)
        .one(&state.db)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("项目 {project_id} 不存在")))?;
    Ok(())
}

fn internal_error(e: impl std::fmt::Display) -> (StatusCode, String) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("服务内部错误: {e}"),
    )
}
