//! artifacts API：产物列表 + 预览文件流（只读，全部经 artifact_domain 领域服务）
//!
//! 文件接口只认登记行 id：路径来自 DB（接口不收 relative_path 参数），
//! 加上 WorkspaceFs 前缀校验双层防线，预览无路径穿越面。

use axum::Json;
use axum::extract::{Path, State};
use axum::http::header::CONTENT_DISPOSITION;
use axum::http::{StatusCode, header::CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::gateway::AppState;
use crate::shared::artifact_domain;
use crate::shared::models::artifact;
use crate::shared::workspace_fs::WorkspaceFs;

/// GET /api/projects/{id}/artifacts：产物列表（updated_at 降序；前端按 artifactType 分组渲染手风琴）
pub async fn list_artifacts(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<Vec<crate::shared::schema::api::ArtifactOut>>, (StatusCode, String)> {
    let rows = artifact_domain::list_artifacts(&state.db, project_id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询产物失败: {e}"),
            )
        })?;
    Ok(Json(rows))
}

/// GET /api/projects/{id}/artifacts/{aid}/file：预览文件流
/// （Content-Type 按扩展名推断；Content-Disposition: inline——md 等首类目标浏览器内联渲染）
pub async fn get_artifact_file(
    State(state): State<AppState>,
    Path((project_id, artifact_id)): Path<(i64, i64)>,
) -> Result<Response, (StatusCode, String)> {
    // 查登记行（跨项目不可见，404 兜底）——路径只来自登记行
    let row = artifact::Entity::find_by_id(artifact_id)
        .filter(crate::shared::models::artifact::Column::ProjectId.eq(project_id))
        .one(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询产物失败: {e}"),
            )
        })?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("产物 {artifact_id} 不存在")))?;

    let ws = WorkspaceFs::open(&state.cfg.workspace_root, project_id);
    let (bytes, content_type) = artifact_domain::read_artifact_file(&ws, &row.relative_path)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("读取产物文件失败: {e}"),
            )
        })?;

    // Content-Disposition：展示名含中文（如 需求规格说明书.md），RFC 6266/5987 要求
    // value 仅可见 ASCII——ASCII 兜底名 + filename* 百分号编码双写
    let ascii_fallback: String = row
        .file_name
        .chars()
        .map(|c| {
            if c.is_ascii() && c != '"' && c != '\\' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded = utf8_percent_encode(&row.file_name, NON_ALPHANUMERIC).to_string();
    let disposition = format!("inline; filename=\"{ascii_fallback}\"; filename*=UTF-8''{encoded}");
    Ok((
        [
            (CONTENT_TYPE, content_type.to_string()),
            (CONTENT_DISPOSITION, disposition),
        ],
        bytes,
    )
        .into_response())
}
