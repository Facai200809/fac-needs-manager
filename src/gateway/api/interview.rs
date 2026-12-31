//! 移动端访谈模式端点（ADR-018）
//!
//! gateway 保持薄边界：校验 + 落库 + 入队。interview 上报不走 Summarize job
//! （ADR-018 对 ADR-017 的模式内偏离：溯源要求原文进上下文，纪要总结破坏
//! "条目↔片段↔录音"对齐）——片段渲染为用户消息直通 Start run。
//! 题卡双通道：SSE（question_card_stream 在 sse.rs）+ 历史 GET（本文件）。

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde::Deserialize;
use serde_json::json;

use crate::gateway::AppState;
use crate::gateway::api::meeting::MAX_FRAGMENT_CHARS;
use crate::gateway::api::meeting::next_fragment_seq;
use crate::shared::interview_domain;
use crate::shared::models::agent_run;
use crate::shared::models::agent_run_job::JobKind;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::chat_message::{ActiveModel as MsgActive, MessageRole};
use crate::shared::models::interview_question_card::{
    Column as CardColumn, Entity as CardEntity, Model as CardModel,
};
use crate::shared::models::meeting_fragment::{
    ActiveModel as FragmentActive, Column as FragmentColumn, Entity as FragmentEntity,
    Model as FragmentModel,
};
use crate::shared::models::project;
use crate::shared::models::recording_chunk::{
    ActiveModel as ChunkActive, Column as ChunkColumn, Entity as ChunkEntity,
};
use crate::shared::queue::NewJob;
use crate::shared::schema::api::{
    FragmentRefDto, InterviewReportAck, InterviewReportIn, QuestionCardDto, RecordingChunkAck,
};
use crate::shared::workspace_fs::WorkspaceFs;

/// 单段时长上限（秒）：防误传整场录音（60s 上报节奏 + 余量）
pub const SEGMENT_MAX_SEC: i32 = 180;
/// 录音 chunk 大小上限（字节）：60s webm 约 1~2MB，8MB 留足余量
pub const RECORDING_CHUNK_MAX_BYTES: usize = 8 * 1024 * 1024;
/// 录音 chunk 时长上限（秒）：60s 契约 + 余量
pub const RECORDING_CHUNK_MAX_SEC: i32 = 120;
/// 题卡历史分页：limit 缺省值 / 上限
const QUESTIONS_DEFAULT_LIMIT: usize = 20;
const QUESTIONS_MAX_LIMIT: usize = 100;

/// 确认项目存在且为 interview 模式；404 项目不存在，400 非 interview 模式
async fn ensure_interview_project(
    state: &AppState,
    project_id: i64,
) -> Result<project::Model, (StatusCode, String)> {
    let proj = project::Entity::find_by_id(project_id)
        .one(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("服务内部错误: {e}"),
            )
        })?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("项目 {project_id} 不存在")))?;
    if proj.mode != interview_domain::MODE_INTERVIEW {
        return Err((
            StatusCode::BAD_REQUEST,
            "项目非 interview 模式：访谈端点仅服务 mode=\"interview\" 项目，\
             会议转写请使用 meeting/transcript"
                .to_string(),
        ));
    }
    Ok(proj)
}

/// POST /api/mobile/projects/{id}/interview/report：访谈片段上行
/// 202 = 已落库并入队 Start；400 校验失败；404 项目不存在
pub async fn ingest_report(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Json(input): Json<InterviewReportIn>,
) -> Result<(StatusCode, Json<InterviewReportAck>), (StatusCode, String)> {
    // 1. 分段校验：非空、单段文本长度受限、时间轴合法（start < end、时长受上限约束）
    if input.segments.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "segments 不能为空".to_string()));
    }
    for seg in &input.segments {
        if seg.text.trim().is_empty() {
            return Err((StatusCode::BAD_REQUEST, "segment.text 不能为空".to_string()));
        }
        if seg.text.chars().count() > MAX_FRAGMENT_CHARS {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("单段文本过长（上限 {MAX_FRAGMENT_CHARS} 字符），请拆段上行"),
            ));
        }
        if seg.start_sec < 0 || seg.start_sec >= seg.end_sec {
            return Err((
                StatusCode::BAD_REQUEST,
                "segment 时间轴非法：要求 0 ≤ startSec < endSec".to_string(),
            ));
        }
        if seg.end_sec - seg.start_sec > SEGMENT_MAX_SEC {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("单段时长超限（上限 {SEGMENT_MAX_SEC} 秒），疑似误传整场录音"),
            ));
        }
    }
    // 2. 项目存在且 mode == interview
    let proj = ensure_interview_project(&state, project_id).await?;
    // 3. seq = 项目内 max+1（共用助手）
    let seq = next_fragment_seq(&state.db, project_id).await?;
    // 4. 片段落库：content = 分段文本拼接（全量保留），start/end 取首尾，
    //    segments = 原始分段 JSON
    let content = input
        .segments
        .iter()
        .map(|s| s.text.trim())
        .collect::<Vec<_>>()
        .join("\n");
    let segments_json = serde_json::to_value(&input.segments).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("服务内部错误: {e}"),
        )
    })?;
    let fragment_id = next_id();
    let fragment = FragmentActive {
        id: Set(fragment_id),
        project_id: Set(project_id),
        seq: Set(seq),
        content: Set(content),
        summary: Set(None),
        start_sec: Set(Some(input.segments[0].start_sec)),
        end_sec: Set(Some(input.segments[input.segments.len() - 1].end_sec)),
        segments: Set(Some(segments_json)),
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
    // 5. interview 模式直通 Start（ADR-018 决策 2：不经纪要前置）：
    //    片段渲染为用户消息落库（带 [fragment:{id}] 标注）→ 入队 Start
    let rendered = interview_domain::render_fragment_turn(&fragment, proj.speaker_map.as_ref());
    let latest = agent_run::Entity::find()
        .filter(agent_run::Column::ProjectId.eq(project_id))
        .order_by_desc(agent_run::Column::Batch)
        .order_by_desc(agent_run::Column::Id)
        .one(&state.db)
        .await
        .map_err(internal_error)?;
    let batch = latest.as_ref().map(|r| r.batch + 1).unwrap_or(1);
    MsgActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        role: Set(MessageRole::User),
        content: Set(json!([{ "type": "text", "text": rendered }])),
        run_id: Set(None),
        batch: Set(Some(batch)),
        turn: Set(None),
        created_at: Set(now_millis()),
    }
    .insert(&state.db)
    .await
    .map_err(internal_error)?;
    let job = state
        .queue
        .enqueue(NewJob {
            project_id,
            kind: JobKind::Start,
            payload: Some(json!({
                "content": rendered,
                "batch": batch,
                "fragmentId": fragment_id,
            })),
        })
        .await
        .map_err(internal_error)?;

    tracing::info!(
        project_id,
        fragment_id,
        job_id = job.id,
        seq,
        batch,
        "访谈片段已上报并入队 Start"
    );
    Ok((
        StatusCode::ACCEPTED,
        Json(InterviewReportAck {
            fragment_id,
            seq,
            job_id: job.id,
        }),
    ))
}

/// 录音 chunk 上行 query 参数
#[derive(Deserialize)]
pub struct RecordingChunkQuery {
    pub seq: i32,
    #[serde(rename = "startSec")]
    pub start_sec: i32,
    #[serde(rename = "endSec")]
    pub end_sec: i32,
}

/// POST /api/mobile/projects/{id}/interview/recording?seq=&startSec=&endSec=：
/// 录音 chunk 落盘（body 为音频字节，recordings/{seq:03}.webm 经 WorkspaceFs）
/// 202 = 已落盘；400 校验失败；404 项目不存在；413 超限
pub async fn upload_recording(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Query(q): Query<RecordingChunkQuery>,
    body: Bytes,
) -> Result<(StatusCode, Json<RecordingChunkAck>), (StatusCode, String)> {
    // 1. 校验：chunk 尺寸/时长受上限约束；seq ≥ 1
    if q.seq < 1 {
        return Err((StatusCode::BAD_REQUEST, "seq 必须从 1 起".to_string()));
    }
    if q.start_sec < 0 || q.start_sec >= q.end_sec {
        return Err((
            StatusCode::BAD_REQUEST,
            "时间轴非法：要求 0 ≤ startSec < endSec".to_string(),
        ));
    }
    if q.end_sec - q.start_sec > RECORDING_CHUNK_MAX_SEC {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("chunk 时长超限（上限 {RECORDING_CHUNK_MAX_SEC} 秒），按 60s 定长切分"),
        ));
    }
    if body.len() > RECORDING_CHUNK_MAX_BYTES {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("chunk 超限（上限 {RECORDING_CHUNK_MAX_BYTES} 字节）"),
        ));
    }
    ensure_interview_project(&state, project_id).await?;

    // 2. 落盘经 WorkspaceFs（domain 红线 §2）；同 seq 重传覆盖同路径文件（幂等）
    let rel = format!("recordings/{:03}.webm", q.seq);
    let ws = WorkspaceFs::open(&state.cfg.workspace_root, project_id);
    ws.write(&rel, &body).await.map_err(internal_error)?;

    // 3. manifest 行 upsert：seq 已存在则覆盖（重传场景），否则插入
    let existing = ChunkEntity::find()
        .filter(ChunkColumn::ProjectId.eq(project_id))
        .filter(ChunkColumn::Seq.eq(q.seq))
        .one(&state.db)
        .await
        .map_err(internal_error)?;
    match existing {
        Some(row) => {
            ChunkActive {
                id: Set(row.id),
                start_sec: Set(q.start_sec),
                end_sec: Set(q.end_sec),
                file_path: Set(rel.clone()),
                ..Default::default()
            }
            .update(&state.db)
            .await
            .map_err(internal_error)?;
        }
        None => {
            ChunkActive {
                id: Set(next_id()),
                project_id: Set(project_id),
                seq: Set(q.seq),
                start_sec: Set(q.start_sec),
                end_sec: Set(q.end_sec),
                file_path: Set(rel.clone()),
                created_at: Set(now_millis()),
            }
            .insert(&state.db)
            .await
            .map_err(internal_error)?;
        }
    }

    tracing::info!(
        project_id,
        seq = q.seq,
        bytes = body.len(),
        "录音 chunk 已落盘"
    );
    Ok((
        StatusCode::ACCEPTED,
        Json(RecordingChunkAck {
            seq: q.seq,
            start_sec: q.start_sec,
            end_sec: q.end_sec,
        }),
    ))
}

/// 表行 → DTO（SSE 与 GET 历史共用组装点）：answered/answer_summary 随表行读取
/// （真实状态，闭合机制修订——不再是读侧推导）
pub(crate) fn card_to_dto(row: &CardModel) -> QuestionCardDto {
    interview_domain::card_row_to_dto(row)
}

/// GET /api/mobile/projects/{id}/interview/questions?after=&limit=：
/// 题卡历史倒序分页（单真源，ADR-018 决策 5 单通道修订）：
/// - 不再过滤 message_id（孤儿卡 = 出卡写表成功但 run 中断未回填，是活卡必须可见）
/// - 游标 after = card_id（主键恒在），order_by_desc(id)，filter(id.lt(after))
/// - limit 缺省 20 上限 100 不变
pub async fn list_question_cards(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Query(q): Query<QuestionsQuery>,
) -> Result<Json<Vec<QuestionCardDto>>, (StatusCode, String)> {
    project::Entity::find_by_id(project_id)
        .one(&state.db)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("项目 {project_id} 不存在")))?;
    let limit = q
        .limit
        .unwrap_or(QUESTIONS_DEFAULT_LIMIT)
        .min(QUESTIONS_MAX_LIMIT);
    let mut query = CardEntity::find()
        .filter(CardColumn::ProjectId.eq(project_id))
        .order_by_desc(CardColumn::Id);
    if let Some(after) = q.after {
        query = query.filter(CardColumn::Id.lt(after));
    }
    let rows = query.all(&state.db).await.map_err(internal_error)?;
    Ok(Json(rows.iter().take(limit).map(card_to_dto).collect()))
}

/// 题卡历史分页 query（after=card_id 游标，严格小于；limit 缺省 20 上限 100）
#[derive(Deserialize)]
pub struct QuestionsQuery {
    pub after: Option<i64>,
    pub limit: Option<usize>,
}

/// 片段溯源富化：kind=fragment 的 ref_id 批量查片段行 → 定位三要素
/// （单条目 sources ≤ 数条，逐条查可接受；查不到的引用返回 None 不硬造）
pub(crate) async fn fragment_ref(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    fragment_id: i64,
) -> Result<Option<FragmentRefDto>, (StatusCode, String)> {
    Ok(FragmentEntity::find_by_id(fragment_id)
        .filter(FragmentColumn::ProjectId.eq(project_id))
        .one(db)
        .await
        .map_err(internal_error)?
        .map(|f: FragmentModel| FragmentRefDto {
            seq: f.seq,
            start_sec: f.start_sec,
            end_sec: f.end_sec,
        }))
}

fn internal_error(e: impl std::fmt::Display) -> (StatusCode, String) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("服务内部错误: {e}"),
    )
}
