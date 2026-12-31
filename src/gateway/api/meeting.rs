//! 移动端会议片段上行（ADR-017 决策 1/2）
//!
//! gateway 保持薄边界：只做校验 + 落库 + 入队，LLM 总结进 worker 队列
//! （JobKind::Summarize）与既有 run 串行体系。片段序号 seq 项目内单调
//! （ingest 时取 max+1），安卓端与排障都按序号对账。

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};

use crate::gateway::AppState;
use crate::shared::models::agent_run_job::JobKind;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::meeting_fragment::{
    ActiveModel as FragmentActive, Column as FragmentColumn, Entity as FragmentEntity,
};
use crate::shared::models::project;
use crate::shared::queue::NewJob;
use crate::shared::schema::api::{MeetingTranscriptAck, MeetingTranscriptIn};

/// 单片段转写原文长度上限（字符）：防单请求撑爆信封/上下文——超长直接 400
/// （调用方该拆段），不做静默截断，溯源原文必须完整。常量化便于调参。
pub const MAX_FRAGMENT_CHARS: usize = 20000;

/// 项目内片段序号分配（transcript/interview 上行共用助手）：项目内 max+1
/// （无片段则 1；不依赖数据库自增，与雪花主键体系一致）
pub(crate) async fn next_fragment_seq(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
) -> Result<i32, (StatusCode, String)> {
    Ok(FragmentEntity::find()
        .filter(FragmentColumn::ProjectId.eq(project_id))
        .order_by_desc(FragmentColumn::Seq)
        .one(db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("服务内部错误: {e}"),
            )
        })?
        .map(|f| f.seq)
        .unwrap_or(0)
        + 1)
}

/// POST /api/mobile/projects/{id}/meeting/transcript：片段上行
/// 202 = 已落库并入队总结；400 内容错误；404 项目不存在；500 内部错误
pub async fn ingest_transcript(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Json(input): Json<MeetingTranscriptIn>,
) -> Result<(StatusCode, Json<MeetingTranscriptAck>), (StatusCode, String)> {
    // 1. content 非空且长度受限
    let content = input.content.trim().to_string();
    if content.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "content 不能为空".to_string()));
    }
    if content.chars().count() > MAX_FRAGMENT_CHARS {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("片段过长（上限 {MAX_FRAGMENT_CHARS} 字符），请拆段上行"),
        ));
    }
    // 2. 项目存在
    project::Entity::find_by_id(project_id)
        .one(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("服务内部错误: {e}"),
            )
        })?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("项目 {project_id} 不存在")))?;
    // 3. seq = 项目内 max+1（共用助手）
    let seq = next_fragment_seq(&state.db, project_id).await?;
    // 4. 片段落库（summary=None 待总结；interview 时间轴列 questionnaire 模式不填）
    let fragment_id = next_id();
    FragmentActive {
        id: Set(fragment_id),
        project_id: Set(project_id),
        seq: Set(seq),
        content: Set(content),
        summary: Set(None),
        start_sec: Set(None),
        end_sec: Set(None),
        segments: Set(None),
        created_at: Set(now_millis()),
    }
    .insert(&state.db)
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("服务内部错误: {e}"),
        )
    })?;
    // 5. 入队 Summarize（LLM 慢 IO 必须进 worker 队列与既有 run 串行体系）
    let job = state
        .queue
        .enqueue(NewJob {
            project_id,
            kind: JobKind::Summarize,
            payload: Some(serde_json::json!({ "fragmentId": fragment_id })),
        })
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("服务内部错误: {e}"),
            )
        })?;

    tracing::info!(
        project_id,
        fragment_id,
        job_id = job.id,
        seq,
        "会议片段已上行并入队总结"
    );
    Ok((
        StatusCode::ACCEPTED,
        Json(MeetingTranscriptAck {
            fragment_id,
            job_id: job.id,
            seq,
        }),
    ))
}
