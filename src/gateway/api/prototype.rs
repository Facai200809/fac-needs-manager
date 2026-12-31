//! prototype API（ADR-021）：触发原型生成入队 + 目录级静态预览（iframe 直嵌）
//!
//! 触发端点不做"已有原型在生成中"的互斥——覆盖语义下重复生成合法，队列 claim
//! 同项目互斥天然保证同项目任务串行，后触发排队。预览不用 ServeDir：逐文件读
//! bytes 走 WorkspaceFs 才有统一前缀校验与项目隔离（domain-extra-rule §2）。

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::gateway::AppState;
use crate::shared::artifact_domain;
use crate::shared::baseline_domain;
use crate::shared::models::artifact::{self, ArtifactType};
use crate::shared::models::baseline;
use crate::shared::models::project;
use crate::shared::queue::NewJob;
use crate::shared::schema::api::{PrototypeGenerateAck, PrototypeGenerateIn};
use crate::shared::workspace_fs::WorkspaceFs;

/// POST /api/projects/{id}/prototype：触发产品原型生成（入队 JobKind::Prototype）。
/// 校验链：项目存在（404）→ baselineId 解析（缺省 = 最新 sealed 基线，无 sealed →
/// 400 no_sealed_baseline；显式指定但非本项目 sealed 基线 → 400 invalid_baseline）
/// → 入队（payload {baselineId, instruction}，经 queue trait 唯一出口）→ 202；
/// 重复触发不拒（覆盖语义）
pub async fn generate_prototype(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    axum::Json(body): axum::Json<PrototypeGenerateIn>,
) -> Result<(StatusCode, Json<PrototypeGenerateAck>), (StatusCode, String)> {
    // 项目存在（404 兜底）
    project::Entity::find_by_id(project_id)
        .one(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询项目失败: {e}"),
            )
        })?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("项目 {project_id} 不存在")))?;

    // 目标基线解析：显式指定必须为该项目 sealed 基线（历史基线合法——前端版本切换
    // 可对任意 sealed 基线生成原型）；缺省 = 最新 sealed
    let baseline = match body.baseline_id {
        Some(bid) => baseline::Entity::find_by_id(bid)
            .filter(baseline::Column::ProjectId.eq(project_id))
            .filter(baseline::Column::Status.eq(baseline::BaselineStatus::Sealed))
            .one(&state.db)
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("查询基线失败: {e}"),
                )
            })?
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    "invalid_baseline: 指定基线不存在或未定稿（sealed）".to_string(),
                )
            })?,
        None => baseline_domain::latest_sealed_baseline(&state.db, project_id)
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("查询基线失败: {e}"),
                )
            })?
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    "no_sealed_baseline: 项目尚无已定稿（sealed）基线，无法生成产品原型"
                        .to_string(),
                )
            })?,
    };

    // 入队（instruction v1 恒 None——字段存在即占位达成，对话迭代预留）
    let payload = serde_json::json!({
        "baselineId": baseline.id,
        "instruction": Option::<String>::None,
    });
    let job = state
        .queue
        .enqueue(NewJob {
            project_id,
            kind: crate::shared::models::agent_run_job::JobKind::Prototype,
            payload: Some(payload),
        })
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("入队失败: {e}")))?;

    Ok((
        StatusCode::ACCEPTED,
        Json(PrototypeGenerateAck {
            job_id: job.id,
            baseline_id: baseline.id,
        }),
    ))
}

/// GET /api/projects/{id}/artifacts/{aid}/preview/{*path}：原型目录级静态预览。
/// ① 登记行存在且属项目且 artifact_type=prototype（否则 404）② 预览根 =
/// relative_path 的父目录（入口 index.html 约定），{*path} 缺省 index.html
/// ③ 全路径 WorkspaceFs 前缀校验（穿越/越界 → 404）④ 逐文件读 bytes + MIME 映射
/// ⑤ html 带 charset=utf-8，无 Content-Disposition attachment
pub async fn preview_artifact_dir(
    State(state): State<AppState>,
    Path((project_id, artifact_id, path)): Path<(i64, i64, String)>,
) -> Result<Response, (StatusCode, String)> {
    // 登记行守卫（跨项目不可见 / 非 prototype 行 → 404）
    let row = artifact::Entity::find_by_id(artifact_id)
        .filter(artifact::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询产物失败: {e}"),
            )
        })?
        .filter(|r| r.artifact_type == ArtifactType::Prototype)
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("原型 {artifact_id} 不存在")))?;

    // 预览根 = 入口 index.html 的父目录；{*path} 缺省 index.html
    let root = row
        .relative_path
        .rsplit_once('/')
        .map(|(dir, _)| dir.to_string())
        .unwrap_or_default();
    let rel = if path.is_empty() || path == "/" {
        "index.html".to_string()
    } else {
        path.trim_start_matches('/').to_string()
    };
    let full = format!("{root}/{rel}");

    let ws = WorkspaceFs::open(&state.cfg.workspace_root, project_id);
    // 读失败（含 resolve 越界/穿越与文件缺失）统一 404，不区分内部错误
    let bytes = ws
        .read(&full)
        .await
        .map_err(|_| (StatusCode::NOT_FOUND, format!("原型文件不存在: {rel}")))?;

    let content_type = artifact_domain::content_type_of(&rel);
    let content_type = if content_type == "text/html" {
        "text/html; charset=utf-8".to_string()
    } else {
        content_type.to_string()
    };
    Ok(([(axum::http::header::CONTENT_TYPE, content_type)], bytes).into_response())
}
