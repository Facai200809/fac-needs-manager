//! chat API：发消息（落库 + 入队 Start/Resume）· 消息历史

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde_json::{json, Value};

use crate::gateway::AppState;
use crate::shared::models::agent_run;
use crate::shared::models::agent_run_job::JobKind;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::chat_message::{self, ActiveModel as MsgActive, MessageRole};
use crate::shared::models::project;
use crate::shared::queue::NewJob;
use crate::shared::schema::api::{ChatAck, ChatIn, ChatOut};

/// 实体 → DTO
fn to_chat_out(m: &chat_message::Model) -> ChatOut {
    ChatOut {
        id: m.id,
        role: m.role.as_str().to_string(),
        content: m.content.clone(),
        run_id: m.run_id,
        batch: m.batch,
        turn: m.turn,
        created_at: m.created_at,
    }
}

/// POST /api/projects/{id}/chat：用户发消息 → 消息立即落库（恢复历史必须已含）→ 入队
///
/// - 无 run 或 run 非 waiting → Start（batch = 最新 run.batch + 1，无 run 则 1）
/// - run waiting → Resume（batch = None；用户回答经 decisions 注入续跑）
pub async fn post_chat(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    Json(input): Json<ChatIn>,
) -> Result<(StatusCode, Json<ChatAck>), (StatusCode, String)> {
    if input.content.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "content 不能为空".to_string()));
    }
    ensure_project(&state, project_id).await?;

    let latest = latest_run(&state, project_id).await?;
    let now = now_millis();
    // 消息 id 先于 payload 生成：deferredInput 需带 [msg:id] 前缀进模型上下文
    // （"忽略续跑"的用户输入经 tool_result 注入，是模型引用对话原话的 id 来源之一；
    // Start 路径不注前缀——同 batch 用户消息由 checkpoint 历史加载时统一注入）
    let msg_id = next_id();

    // 坐标与 job kind 判定
    // 会话级 LLM 选择透传进 job payload（Start/Resume 均携带）
    let llm_fields = json!({
        "provider": input.provider,
        "model": input.model,
    });
    let (batch, kind, mut payload, content_json) = match &latest {
        Some(run) if run.status == "waiting" => {
            // waiting 时的纯文本输入不再充当答卷（结构化答卷由问卷 submit 接口承接）：
            // 走"忽略续跑"通道——decisions 全部置空（挂起问题不作答、问卷轮保持
            // collecting），用户输入经 deferredInput 进 payload；worker 注入
            // "用户暂时忽略了本轮提问 + 新输入"的 tool_result 续跑，batch 收口后
            // 若问题仍未作答则自动重回挂起态
            let suspended_calls = run
                .state
                .as_ref()
                .and_then(|s| s.get("suspendedCalls"))
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let decisions: Vec<Value> = suspended_calls
                .iter()
                .map(|sc| {
                    json!({
                        "toolUseId": sc.get("toolUseId").cloned().unwrap_or(Value::Null),
                        "value": Value::Null,
                    })
                })
                .collect();
            let content_json = json!([{ "type": "text", "text": input.content }]);
            (
                None,
                JobKind::Resume,
                json!({
                    "decisions": decisions,
                    "deferredInput": format!("[msg:{msg_id}] {}", input.content),
                }),
                content_json,
            )
        }
        Some(run) => (
            Some(run.batch + 1),
            JobKind::Start,
            json!({ "content": input.content, "batch": run.batch + 1 }),
            json!([{ "type": "text", "text": input.content }]),
        ),
        None => (
            Some(1),
            JobKind::Start,
            json!({ "content": input.content, "batch": 1 }),
            json!([{ "type": "text", "text": input.content }]),
        ),
    };
    if let (Some(obj), Some(fields)) = (payload.as_object_mut(), llm_fields.as_object()) {
        for (k, v) in fields {
            if !v.is_null() {
                obj.insert(k.clone(), v.clone());
            }
        }
    }

    // 消息先落库（id 用前置生成的 msg_id）
    let active = MsgActive {
        id: Set(msg_id),
        project_id: Set(project_id),
        role: Set(MessageRole::User),
        content: Set(content_json),
        run_id: Set(None),
        batch: Set(batch),
        turn: Set(None),
        created_at: Set(now),
    };
    let message = active.insert(&state.db).await.map_err(internal_error)?;

    // 再入队
    let job = state
        .queue
        .enqueue(NewJob {
            project_id,
            kind: kind.clone(),
            payload: Some(payload),
        })
        .await
        .map_err(internal_error)?;

    tracing::info!(project_id, job_id = job.id, kind = ?kind, message_id = message.id, "chat 已入队");
    Ok((
        StatusCode::ACCEPTED,
        Json(ChatAck {
            project_id,
            job_id: job.id,
            job_kind: kind.as_str().to_string(),
        }),
    ))
}

/// 由 run.state.suspendedCalls + [(question_key, answer)] 生成 Resume decisions。
///
/// answer=None 表示该题 skipped（value 注入"（用户跳过）"，ADR-009 Q4 决议）。
/// 每个挂起调用生成一条 decision：value 为其可回答问题子集的 JSON 文本
/// [{questionId, answer, roundId}]；roundId 供 Agent 溯源引用（requirement_write
/// sources kind=questionnaire 的 ref_id）。无可匹配问题的调用 value=None
/// （恢复时按跳过语义注入）。
pub(crate) fn build_decisions(
    run_state: Option<&Value>,
    answers: &[(String, Option<String>)],
    round_id: Option<i64>,
) -> anyhow::Result<Vec<Value>> {
    let suspended_calls = run_state
        .and_then(|s| s.get("suspendedCalls"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut decisions = Vec::new();
    for sc in &suspended_calls {
        let own: Vec<Value> = question_keys_of(sc)
            .iter()
            .filter_map(|key| {
                answers
                    .iter()
                    .find(|(k, _)| k == key)
                    .map(|(k, a)| {
                        json!({
                            "questionId": k,
                            "answer": a.clone().unwrap_or_else(|| "（用户跳过）".to_string()),
                            "roundId": round_id,
                        })
                    })
            })
            .collect();
        let value = if own.is_empty() {
            None
        } else {
            serde_json::to_string(&own).ok()
        };
        decisions.push(json!({
            "toolUseId": sc.get("toolUseId").cloned().unwrap_or(Value::Null),
            "value": value,
        }));
    }
    Ok(decisions)
}

/// 提取某挂起调用可回答的 question_key 列表（question_id 缺省回退"调用 id-下标"，
/// 与 runner.rs 出卷回退规则同源：多调用挂起下跨调用不碰撞）
pub(crate) fn question_keys_of(sc: &Value) -> Vec<String> {
    let tid = sc
        .get("toolUseId")
        .and_then(|v| v.as_str())
        .unwrap_or("call");
    sc.get("args")
        .and_then(|a| a.get("questions"))
        .and_then(|q| q.as_array())
        .map(|qs| {
            qs.iter()
                .enumerate()
                .map(|(i, q)| {
                    q.get("question_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("{tid}-{i}"))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// GET /api/projects/{id}/chat：消息历史（SSE 断线补拉也可走消息表）
pub async fn list_chat(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<Vec<ChatOut>>, (StatusCode, String)> {
    ensure_project(&state, project_id).await?;
    // batch=0 是原型等系统管线 run 的专属批次（ADR-021），聊天历史不呈现；
    // batch=None（Resume 答复消息）与 batch≥1 照常呈现
    let rows = chat_message::Entity::find()
        .filter(chat_message::Column::ProjectId.eq(project_id))
        .filter(
            sea_orm::Condition::any()
                .add(chat_message::Column::Batch.is_null())
                .add(chat_message::Column::Batch.gt(0)),
        )
        .order_by_asc(chat_message::Column::CreatedAt)
        .order_by_asc(chat_message::Column::Id)
        .all(&state.db)
        .await
        .map_err(internal_error)?;
    Ok(Json(rows.iter().map(to_chat_out).collect()))
}

/// 确认项目存在
async fn ensure_project(state: &AppState, project_id: i64) -> Result<(), (StatusCode, String)> {
    project::Entity::find_by_id(project_id)
        .one(&state.db)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("项目 {project_id} 不存在")))?;
    Ok(())
}

/// 项目最新 run
async fn latest_run(
    state: &AppState,
    project_id: i64,
) -> Result<Option<agent_run::Model>, (StatusCode, String)> {
    agent_run::Entity::find()
        .filter(agent_run::Column::ProjectId.eq(project_id))
        .order_by_desc(agent_run::Column::Batch)
        .order_by_desc(agent_run::Column::Id)
        .one(&state.db)
        .await
        .map_err(internal_error)
}

fn internal_error(e: impl std::fmt::Display) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, format!("服务内部错误: {e}"))
}
