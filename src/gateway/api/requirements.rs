//! requirements API：需求看板列表 / 详情（含 sources 与 clarifications）
//! + 用户侧动作端点（confirm/rollback/retire，确认权在人，ADR-004 修订）
//!
//! 动作端点而非 PATCH status：三个动作有独立守卫与副作用，独立端点让
//! 409/404/400 语义各自精确，也让"确认权在人"在接口面上可见（不存在通用改状态通道）。
//!
//! clarifications 段数据来源为问卷表聚合（ADR-009 Q1：clarifications 表冻结不再写入）。

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde::Deserialize;
use serde_json::json;

use crate::gateway::AppState;
use crate::shared::events::{EV_REQUIREMENT_UPDATED, RunEvent, notify_event};
use crate::shared::models::questionnaire_item::{
    Column as ItemColumn, Entity as ItemEntity, ItemStatus,
};
use crate::shared::models::questionnaire_round::{
    Column as RoundColumn, Entity as RoundEntity, RoundStatus,
};
use crate::shared::models::requirement;
use crate::shared::requirement_domain::{self, RequirementView, UserOpError, WriteError};
use crate::shared::schema::api::{
    ClarificationOut, RequirementActionIn, RequirementDetail, RequirementOut, RequirementSourceOut,
};

/// 领域模型 → 出参 DTO（转换点单一化：requirement_domain::requirement_out）
fn to_requirement_out(m: &requirement::Model) -> RequirementOut {
    requirement_domain::requirement_out(m)
}

/// 动作成功后的 SSE 通知（best-effort：生效优先，通知失败不回滚——与 seal/登记同哲学）
async fn notify_requirement_updated(state: &AppState, project_id: i64, req: &requirement::Model) {
    if let Err(e) = notify_event(
        &state.db,
        &RunEvent {
            project_id,
            kind: EV_REQUIREMENT_UPDATED.to_string(),
            payload: json!({
                "requirementId": req.id,
                "originId": req.origin_id,
                "status": req.status.as_str(),
                "version": req.version,
                "baselineId": req.baseline_id,
            }),
        },
    )
    .await
    {
        tracing::warn!(project_id, requirement_id = req.id, error = %e, "requirement_updated 通知失败");
    }
}

/// 动作端点错误映射：NoOpenBaseline → 409（周期状态问题而非权限问题，前端据此
/// 渲染"开新变更周期"引导）；NotFound → 404；NotConfirmed → 409；RationaleRequired → 400
fn user_op_error_response(e: &UserOpError) -> Response {
    let (status, reason) = match e {
        UserOpError::NoOpenBaseline => (StatusCode::CONFLICT, "no_open_baseline"),
        UserOpError::NotFound(_) => (StatusCode::NOT_FOUND, "not_found"),
        UserOpError::NotConfirmed => (StatusCode::CONFLICT, "not_confirmed"),
        UserOpError::RationaleRequired => (StatusCode::BAD_REQUEST, "rationale_required"),
        UserOpError::Baseline(_) | UserOpError::State(_) | UserOpError::Db(_) => {
            (StatusCode::INTERNAL_SERVER_ERROR, "internal")
        }
    };
    let body = json!({ "reason": reason, "message": e.to_string() });
    (status, Json(body)).into_response()
}

#[derive(Deserialize)]
pub struct ListViewQuery {
    /// 缺省 active（看板三列）；retired = 已废弃筛选
    pub view: Option<String>,
    /// 指定基线条目集（看板按基线切换，服务端过滤）；缺省 active scope
    #[serde(rename = "baselineId")]
    pub baseline_id: Option<i64>,
}

/// GET /api/projects/{id}/requirements?view=active|retired&baselineId=：
/// 需求条目列表，走 requirement_domain::list_requirements
/// （Active + baselineId = 指定周期条目集；Active 缺省 = active/最新基线条目集；
/// Retired = 已废弃筛选，全项目已删行）
pub async fn list_requirements(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Query(q): Query<ListViewQuery>,
) -> Result<Json<Vec<RequirementOut>>, (StatusCode, String)> {
    let view = match q.view.as_deref() {
        None | Some("active") => RequirementView::Active,
        Some("retired") => RequirementView::Retired,
        Some(other) => {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("未知 view: {other}（可选 active/retired）"),
            ));
        }
    };
    let rows = requirement_domain::list_requirements(&state.db, project_id, view, q.baseline_id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询需求失败: {e}"),
            )
        })?;
    Ok(Json(rows))
}

/// GET /api/projects/{id}/requirements/{rid}：需求详情（含 sources / clarifications）
/// 走 requirement_domain::get_requirement（已删条目 404，与列表口径一致）
pub async fn get_requirement(
    State(state): State<AppState>,
    Path((project_id, rid)): Path<(i64, i64)>,
) -> Result<Json<RequirementDetail>, (StatusCode, String)> {
    let (req, sources) = requirement_domain::get_requirement(&state.db, project_id, rid)
        .await
        .map_err(|e: WriteError| match e {
            WriteError::NotFound(_) => (StatusCode::NOT_FOUND, format!("需求 {rid} 不存在")),
            other => (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询需求失败: {other}"),
            ),
        })?;

    // clarifications 段：该项目全部 submitted 轮次的 items 聚合（时间升序）。
    // DTO 形状不变（前端零改动），只换数据来源；clarifications 表冻结不写。
    // 按 requirement 过滤属 Q7 决议 v1 不做（溯源经 requirement_sources 反向引用）。
    let rounds = RoundEntity::find()
        .filter(RoundColumn::ProjectId.eq(project_id))
        .filter(RoundColumn::Status.eq(RoundStatus::Submitted))
        .order_by_asc(RoundColumn::CreatedAt)
        .order_by_asc(RoundColumn::Id)
        .all(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询问卷失败: {e}"),
            )
        })?;

    let mut clarifications = Vec::new();
    for round in &rounds {
        let items = ItemEntity::find()
            .filter(ItemColumn::RoundId.eq(round.id))
            .order_by_asc(ItemColumn::SortOrder)
            .order_by_asc(ItemColumn::Id)
            .all(&state.db)
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("查询问卷题目失败: {e}"),
                )
            })?;
        for item in items {
            let status = match item.status {
                ItemStatus::Unanswered => "open",
                ItemStatus::Answered => "answered",
                ItemStatus::Skipped => "skipped",
            };
            clarifications.push(ClarificationOut {
                id: item.id,
                question: item.question,
                options: item.options,
                answer: item.answer,
                status: status.to_string(),
                created_at: item.created_at,
                answered_at: item.answered_at,
            });
        }
    }

    Ok(Json(RequirementDetail {
        requirement: to_requirement_out(&req),
        sources: {
            let mut out = Vec::with_capacity(sources.len());
            for s in &sources {
                // fragment 溯源富化（ADR-018）：查片段行附录音跳转定位三要素
                let fragment = if matches!(
                    s.kind,
                    crate::shared::models::requirement_source::SourceKind::Fragment
                ) {
                    crate::gateway::api::interview::fragment_ref(&state.db, project_id, s.ref_id)
                        .await?
                } else {
                    None
                };
                out.push(RequirementSourceOut {
                    id: s.id,
                    kind: s.kind.as_str().to_string(),
                    ref_id: s.ref_id,
                    quote: s.quote.clone(),
                    fragment,
                    created_at: s.created_at,
                });
            }
            out
        },
        clarifications,
    }))
}

/// POST /api/projects/{id}/requirements/{rid}/confirm：用户确认（幂等：已确认返回 200）
pub async fn confirm_requirement(
    State(state): State<AppState>,
    Path((project_id, rid)): Path<(i64, i64)>,
) -> Result<Json<RequirementOut>, Response> {
    match requirement_domain::user_confirm(&state.db, project_id, rid).await {
        Ok(req) => {
            notify_requirement_updated(&state, project_id, &req).await;
            Ok(Json(to_requirement_out(&req)))
        }
        Err(e) => Err(user_op_error_response(&e)),
    }
}

/// POST /api/projects/{id}/requirements/{rid}/rollback：用户回退待确认（confirmed → drafted，version+1）
pub async fn rollback_requirement(
    State(state): State<AppState>,
    Path((project_id, rid)): Path<(i64, i64)>,
) -> Result<Json<RequirementOut>, Response> {
    match requirement_domain::user_rollback(&state.db, project_id, rid).await {
        Ok(req) => {
            notify_requirement_updated(&state, project_id, &req).await;
            Ok(Json(to_requirement_out(&req)))
        }
        Err(e) => Err(user_op_error_response(&e)),
    }
}

/// POST /api/projects/{id}/requirements/{rid}/retire：用户废弃（rationale 必填，软删 + 登记）
pub async fn retire_requirement(
    State(state): State<AppState>,
    Path((project_id, rid)): Path<(i64, i64)>,
    body: Option<Json<RequirementActionIn>>,
) -> Result<Json<RequirementOut>, Response> {
    // retire 无 body / rationale 缺省视为空 → RationaleRequired 400
    let rationale = body
        .and_then(|Json(input)| input.rationale)
        .unwrap_or_default();
    match requirement_domain::user_retire(&state.db, project_id, rid, rationale).await {
        Ok(outcome) => {
            notify_requirement_updated(&state, project_id, &outcome.requirement).await;
            Ok(Json(to_requirement_out(&outcome.requirement)))
        }
        Err(e) => Err(user_op_error_response(&e)),
    }
}
