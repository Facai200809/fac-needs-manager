//! baselines API：基线列表 / 活跃 / 详情（只读，全部经 baseline_domain 领域服务，
//! 保证进度口径 pendingCount 现算规则单点维护）

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::gateway::AppState;
use crate::shared::baseline_domain;

/// GET /api/projects/{id}/baselines：基线列表（status/items/pendingCount，versionNo 降序）
pub async fn list_baselines(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<Vec<crate::shared::schema::api::BaselineOut>>, (StatusCode, String)> {
    let rows = baseline_domain::list_with_progress(&state.db, project_id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询基线失败: {e}"),
            )
        })?;
    Ok(Json(rows))
}

/// GET /api/projects/{id}/baselines/active：活跃基线（前端工作面板"当前周期"卡）；无 → 204
pub async fn get_active_baseline(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Response, (StatusCode, String)> {
    let baseline = baseline_domain::active_baseline(&state.db, project_id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询活跃基线失败: {e}"),
            )
        })?;
    match baseline {
        Some(b) => {
            let out = baseline_domain::get_with_progress(&state.db, project_id, b.id)
                .await
                .map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("查询基线失败: {e}"),
                    )
                })?
                .ok_or_else(|| (StatusCode::NOT_FOUND, format!("基线 {} 不存在", b.id)))?;
            Ok(Json(out).into_response())
        }
        None => Ok(StatusCode::NO_CONTENT.into_response()),
    }
}

/// GET /api/projects/{id}/baselines/seal-blocked：定稿阻断展示态（ADR-015 修订
/// 阻断交互的持久化推导源，判定真源在领域服务 seal_blocked_status）；前端刷新/
/// 重连后据此重建"定稿被拦下"提示卡，SSE seal_blocked 只管实时提醒
pub async fn get_seal_blocked(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<crate::shared::baseline_domain::SealBlockedStatus>, (StatusCode, String)> {
    let status = baseline_domain::seal_blocked_status(&state.db, project_id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询定稿阻断态失败: {e}"),
            )
        })?;
    Ok(Json(status))
}

/// GET /api/projects/{id}/baselines/{bid}：基线详情（含 items）；404
pub async fn get_baseline(
    State(state): State<AppState>,
    Path((project_id, bid)): Path<(i64, i64)>,
) -> Result<Json<crate::shared::schema::api::BaselineOut>, (StatusCode, String)> {
    let out = baseline_domain::get_with_progress(&state.db, project_id, bid)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询基线失败: {e}"),
            )
        })?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("基线 {bid} 不存在")))?;
    Ok(Json(out))
}
