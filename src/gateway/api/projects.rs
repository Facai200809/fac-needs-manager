//! 项目 API：创建（multipart：名称/描述/附件）· 列表 · 详情 · 编辑 · 软删除

use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};

use crate::gateway::AppState;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::project;
use crate::shared::schema::api::{ProjectOut, ProjectUpdateIn};
use crate::shared::workspace_fs::WorkspaceFs;

/// 实体 → DTO
pub(crate) fn to_project_out(m: &project::Model) -> ProjectOut {
    ProjectOut {
        id: m.id,
        name: m.name.clone(),
        description: m.description.clone(),
        mode: m.mode.clone(),
        created_at: m.created_at,
        updated_at: m.updated_at,
    }
}

/// POST /api/projects：multipart 名称/描述/附件（附件落 workspace uploads/）
pub async fn create_project(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> anyhow::Result<(StatusCode, Json<ProjectOut>), (StatusCode, String)> {
    let mut name = String::new();
    let mut description = String::new();
    // 管线模式（ADR-018）：缺省 questionnaire；interview 项目创建即预置 open 基线
    // （ensure_initial_baseline 对全部项目生效，requirement_write 的 ADR-013 守卫
    // 在首个片段 run 时即被满足——开周期不是模型权）
    let mut mode = crate::shared::interview_domain::MODE_QUESTIONNAIRE.to_string();
    let mut attachments: Vec<(String, Vec<u8>)> = Vec::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("multipart 解析失败: {e}")))?
    {
        match field.name().unwrap_or("") {
            "name" => {
                name = field
                    .text()
                    .await
                    .map_err(|e| (StatusCode::BAD_REQUEST, format!("读取 name 失败: {e}")))?;
            }
            "description" => {
                description = field.text().await.map_err(|e| {
                    (
                        StatusCode::BAD_REQUEST,
                        format!("读取 description 失败: {e}"),
                    )
                })?;
            }
            "mode" => {
                mode = field
                    .text()
                    .await
                    .map_err(|e| (StatusCode::BAD_REQUEST, format!("读取 mode 失败: {e}")))?;
            }
            "attachments" => {
                let file_name = field
                    .file_name()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "attachment.bin".to_string());
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|e| (StatusCode::BAD_REQUEST, format!("读取附件失败: {e}")))?;
                attachments.push((sanitize_basename(&file_name), bytes.to_vec()));
            }
            _ => {}
        }
    }

    if name.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "name 不能为空".to_string()));
    }
    let mode = mode.trim().to_string();
    if mode != crate::shared::interview_domain::MODE_QUESTIONNAIRE
        && mode != crate::shared::interview_domain::MODE_INTERVIEW
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "mode 仅支持 questionnaire / interview".to_string(),
        ));
    }

    // 项目 insert 与基线 #1 同事务（ADR-011：资产自诞生有归属——项目存在而基线缺失
    // 的中间态会破坏"资产必有归属"不变量；ensure_initial_baseline 幂等，事务重试安全）
    let now = now_millis();
    let active = project::ActiveModel {
        id: Set(next_id()),
        name: Set(name.trim().to_string()),
        description: Set(description),
        mode: Set(mode),
        speaker_map: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        deleted_at: Set(None),
    };
    let tx = state.db.begin().await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("开启事务失败: {e}"),
        )
    })?;
    let model = active.insert(&tx).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("创建项目失败: {e}"),
        )
    })?;
    crate::shared::baseline_domain::ensure_initial_baseline(&tx, model.id)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("挂接基线失败: {e}"),
            )
        })?;
    tx.commit().await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("提交事务失败: {e}"),
        )
    })?;

    // 附件落 WorkspaceFs（唯一 fs 入口）；解析由 Agent 经 parse_document 按需触发
    let ws = WorkspaceFs::open(&state.cfg.workspace_root, model.id);
    ws.prepare().await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("创建工作空间失败: {e}"),
        )
    })?;
    for (basename, bytes) in &attachments {
        let rel = format!("uploads/{basename}");
        ws.write(&rel, bytes).await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("保存附件失败: {e}"),
            )
        })?;
    }

    tracing::info!(
        project_id = model.id,
        attachments = attachments.len(),
        "项目已创建"
    );
    Ok((StatusCode::CREATED, Json(to_project_out(&model))))
}

/// GET /api/projects：项目列表（未删除）
pub async fn list_projects(
    State(state): State<AppState>,
) -> Result<Json<Vec<ProjectOut>>, (StatusCode, String)> {
    let rows = project::Entity::find()
        .filter(project::Column::DeletedAt.is_null())
        .order_by_desc(project::Column::CreatedAt)
        .all(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询项目失败: {e}"),
            )
        })?;
    Ok(Json(rows.iter().map(to_project_out).collect()))
}

/// GET /api/projects/{id}：项目详情
pub async fn get_project(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<ProjectOut>, (StatusCode, String)> {
    let model = project::Entity::find_by_id(id)
        .one(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询项目失败: {e}"),
            )
        })?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("项目 {id} 不存在")))?;
    Ok(Json(to_project_out(&model)))
}

/// PUT /api/projects/{id}：改名 / 改描述（未删除项目；name 去首尾空白后不得为空）
pub async fn update_project(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<ProjectUpdateIn>,
) -> Result<Json<ProjectOut>, (StatusCode, String)> {
    let model = find_alive(&state, id).await?;
    if input.name.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "name 不能为空".to_string()));
    }
    let mut active: project::ActiveModel = model.into();
    active.name = Set(input.name.trim().to_string());
    active.description = Set(input.description);
    active.updated_at = Set(now_millis());
    let model = active.update(&state.db).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("更新项目失败: {e}"),
        )
    })?;
    tracing::info!(project_id = id, "项目已更新");
    Ok(Json(to_project_out(&model)))
}

/// DELETE /api/projects/{id}：软删除（deleted_at 置为当前时间；列表与详情接口即不再可见）
pub async fn delete_project(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, (StatusCode, String)> {
    let model = find_alive(&state, id).await?;
    let mut active: project::ActiveModel = model.into();
    active.deleted_at = Set(Some(now_millis()));
    active.updated_at = Set(now_millis());
    active.update(&state.db).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("删除项目失败: {e}"),
        )
    })?;
    tracing::info!(project_id = id, "项目已软删除");
    Ok(StatusCode::NO_CONTENT)
}

/// 按 id 查未删除项目；不存在（含已删除）返回 404
async fn find_alive(state: &AppState, id: i64) -> Result<project::Model, (StatusCode, String)> {
    project::Entity::find_by_id(id)
        .filter(project::Column::DeletedAt.is_null())
        .one(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询项目失败: {e}"),
            )
        })?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("项目 {id} 不存在")))
}

/// 附件名净化：保留文件名主体，去除路径分隔与危险字符
fn sanitize_basename(name: &str) -> String {
    let base = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("attachment.bin")
        .to_string();
    let cleaned: String = base
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '（' | '）' | ' '))
        .collect();
    if cleaned.is_empty() || cleaned.starts_with('.') {
        "attachment.bin".to_string()
    } else {
        cleaned
    }
}
