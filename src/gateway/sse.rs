//! SSE 实时流：历史回放（消息表 + 未完成 run 状态）+ LISTEN fde_events 实时推送
//!
//! 断线重连：Last-Event-ID 后从消息表补拉（只补 chat_message 事件）。
//! 移动端问卷专用流（questionnaire_stream）与主 stream 共用 spawn_fde_listener
//! 监听骨架（重连退避 / 断开归还 / 过滤逻辑单点实现，ADR-017）。

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use futures::StreamExt;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use crate::gateway::AppState;
use crate::shared::events::{
    EV_AGENT_DELTA, EV_AGENT_SUSPENDED, EV_ARTIFACT_UPDATED, EV_QUESTION_CARDS_CHANGED,
    EV_QUESTIONNAIRE_UPDATED, EV_REQUIREMENT_UPDATED, EV_RUN_FAILED, EV_RUN_FINISHED,
    EV_RUN_STARTED,
};
use crate::shared::models::agent_run;
use crate::shared::models::chat_message;

/// GET /api/projects/{id}/stream
pub async fn stream(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
    headers: HeaderMap,
) -> Result<Sse<impl futures::Stream<Item = Result<Event, Infallible>>>, (StatusCode, String)> {
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(64);

    // Last-Event-ID：断线重连只补拉该 ID 之后的消息
    let last_event_id = headers
        .get("Last-Event-ID")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok());

    let mut query = chat_message::Entity::find()
        .filter(chat_message::Column::ProjectId.eq(project_id))
        // batch=0 是原型等系统管线 run 的专属批次（ADR-021），聊天流不呈现
        .filter(
            sea_orm::Condition::any()
                .add(chat_message::Column::Batch.is_null())
                .add(chat_message::Column::Batch.ne(0)),
        )
        .order_by_asc(chat_message::Column::CreatedAt)
        .order_by_asc(chat_message::Column::Id);
    if let Some(last_id) = last_event_id {
        query = query.filter(chat_message::Column::Id.gt(last_id));
    }
    let messages = query.all(&state.db).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("回放历史失败: {e}"),
        )
    })?;

    // ── 1+2. 历史回放（消息表 + 未完成 run 状态）──
    // 回放事件直接惰性拼接在实时流前面（不经过 mpsc channel）：
    // 若经有界 channel 预写入，历史条数超过容量时 send().await 会因
    // 消费者尚未启动（handler 未返回）而永久阻塞，导致响应头发不出去。
    let mut replay: Vec<Result<Event, Infallible>> = Vec::new();
    for m in &messages {
        let data = json!({
            "id": m.id,
            "role": m.role.as_str(),
            "content": m.content,
            "runId": m.run_id,
            "batch": m.batch,
            "turn": m.turn,
            "createdAt": m.created_at,
        });
        replay.push(Ok(Event::default()
            .event("chat_message")
            .id(m.id.to_string())
            .data(data.to_string())));
    }

    let latest = agent_run::Entity::find()
        .filter(agent_run::Column::ProjectId.eq(project_id))
        .order_by_desc(agent_run::Column::Batch)
        .order_by_desc(agent_run::Column::Id)
        .one(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询 run 失败: {e}"),
            )
        })?;
    let latest_id = latest.as_ref().map(|r| r.id);
    if let Some(run) = latest {
        // 失败 run 带上原始报错（落库于 summary）：刷新后前端仍能还原错误详情
        let error = if run.status == "failed" {
            run.summary.clone()
        } else {
            None
        };
        replay.push(Ok(Event::default().event("run_status").data(
            json!({
                "runId": run.id,
                "status": run.status,
                "batch": run.batch,
                "turn": run.turn,
                "state": run.state,
                "error": error,
            })
            .to_string(),
        )));
    }

    // batch=0 系统管线 run（ADR-021 原型）状态回放：聊天 run（batch≥1）按 batch
    // 降序恒排前，batch=0 不会命中上面的 latest——单独补发，前端原型页据此在
    // 刷新/重连后重建"生成中/失败/完成"三态（对话页按 batch=0 过滤忽略）
    let proto_run = agent_run::Entity::find()
        .filter(agent_run::Column::ProjectId.eq(project_id))
        .filter(agent_run::Column::Batch.eq(0))
        .order_by_desc(agent_run::Column::Id)
        .one(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("查询 run 失败: {e}"),
            )
        })?;
    if let Some(run) = proto_run.filter(|r| latest_id != Some(r.id)) {
        let error = if run.status == "failed" {
            run.summary.clone()
        } else {
            None
        };
        replay.push(Ok(Event::default().event("run_status").data(
            json!({
                "runId": run.id,
                "status": run.status,
                "batch": run.batch,
                "turn": run.turn,
                "state": run.state,
                "error": error,
            })
            .to_string(),
        )));
    }

    // ── 3. LISTEN fde_events 实时推送（后台任务） ──
    // 连接断开不再放弃：退避重连自愈；客户端断开时立即退出并归还池连接。
    let pool = state.db.get_postgres_connection_pool().clone();
    let db = state.db.clone();
    spawn_fde_listener(
        pool,
        project_id,
        tx,
        &[
            EV_RUN_STARTED,
            EV_AGENT_DELTA,
            EV_AGENT_SUSPENDED,
            EV_RUN_FINISHED,
            EV_RUN_FAILED,
            EV_QUESTIONNAIRE_UPDATED,
            EV_ARTIFACT_UPDATED,
            EV_REQUIREMENT_UPDATED,
        ],
        // 事件原文直通（主流行为不变：kind 即事件名，payload 原样转发）
        Box::new(move |kind: &str, payload: Value| {
            let ev = Event::default().event(kind).data(payload.to_string());
            Box::pin(async move { Some(Ok(ev)) })
                as futures::future::BoxFuture<'static, Option<Result<Event, Infallible>>>
        }),
        // 重连后重发最新 run 状态：补齐断连窗口内错过的事件，前端状态可自愈
        // （聊天 run batch≥1 + batch=0 系统管线 run 各补一条，前端按 batch 消费）
        Box::new(move || {
            let db = db.clone();
            Box::pin(async move {
                let mut out = Vec::new();
                let runs: Vec<agent_run::Model> = [
                    // 最新聊天 run（batch 降序首个）
                    agent_run::Entity::find()
                        .filter(agent_run::Column::ProjectId.eq(project_id))
                        .filter(agent_run::Column::Batch.gt(0))
                        .order_by_desc(agent_run::Column::Batch)
                        .order_by_desc(agent_run::Column::Id)
                        .one(&db)
                        .await
                        .ok()
                        .flatten(),
                    // 最新 batch=0 系统管线 run
                    agent_run::Entity::find()
                        .filter(agent_run::Column::ProjectId.eq(project_id))
                        .filter(agent_run::Column::Batch.eq(0))
                        .order_by_desc(agent_run::Column::Id)
                        .one(&db)
                        .await
                        .ok()
                        .flatten(),
                ]
                .into_iter()
                .flatten()
                .collect();
                for run in runs {
                    let ev = Event::default().event("run_status").data(
                        json!({
                            "runId": run.id,
                            "status": run.status,
                            "batch": run.batch,
                            "turn": run.turn,
                            "state": run.state,
                            "error": if run.status == "failed" { run.summary.clone() } else { None },
                        })
                        .to_string(),
                    );
                    out.push(Ok(ev));
                }
                out
            }) as futures::future::BoxFuture<'static, Vec<Result<Event, Infallible>>>
        }),
    );

    // 回放段（惰性）+ 实时段（PgListener 后台任务经 channel 投递）拼接
    let stream = futures::stream::iter(replay).chain(ReceiverStream::new(rx));
    Ok(Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    ))
}

/// GET /api/mobile/projects/{id}/stream/questionnaires：问卷专用 SSE（ADR-017）
///
/// 回放段：该项目全部 collecting 轮 → assemble_round 组装整轮 DTO
/// （含 items 全量题目结构，安卓端免二次拉取）。实时段：只收
/// questionnaire_updated 事件，收到后按 payload.roundId 重查轮次 →
/// assemble_round → 发整轮 DTO——SSE payload 富化走"gateway 重查"而非 NOTIFY
/// 加大（NOTIFY payload 保持 {roundId,status,progress} 不变，前端零影响且完全
/// 绕开 8000B 信封上限；数据真源仍是 DB，SSE 推的是读侧快照）。轮次按当前
/// 状态原样发，安卓端以 status 判断。
pub async fn questionnaire_stream(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Sse<impl futures::Stream<Item = Result<Event, Infallible>>>, (StatusCode, String)> {
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(64);

    // 回放段：全部 collecting 轮整轮 DTO（惰性拼接，同主 stream 的 channel 容量规避）
    let rounds = crate::shared::models::questionnaire_round::Entity::find()
        .filter(crate::shared::models::questionnaire_round::Column::ProjectId.eq(project_id))
        .filter(
            crate::shared::models::questionnaire_round::Column::Status
                .eq(crate::shared::models::questionnaire_round::RoundStatus::Collecting),
        )
        .order_by_asc(crate::shared::models::questionnaire_round::Column::CreatedAt)
        .order_by_asc(crate::shared::models::questionnaire_round::Column::Id)
        .all(&state.db)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("回放问卷轮次失败: {e}"),
            )
        })?;
    let mut replay: Vec<Result<Event, Infallible>> = Vec::new();
    for round in &rounds {
        let dto = crate::gateway::api::questionnaire::assemble_round(&state.db, round)
            .await
            .map_err(|(_, msg)| (StatusCode::INTERNAL_SERVER_ERROR, msg))?;
        replay.push(Ok(Event::default().event(EV_QUESTIONNAIRE_UPDATED).data(
            serde_json::to_string(&dto).map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("序列化轮次失败: {e}"),
                )
            })?,
        )));
    }

    let pool = state.db.get_postgres_connection_pool().clone();
    // 两个回调各自持有连接克隆（move 闭包不能共享同一所有权）
    let db_event = state.db.clone();
    let db_reconnect = state.db.clone();
    spawn_fde_listener(
        pool,
        project_id,
        tx,
        &[EV_QUESTIONNAIRE_UPDATED],
        // 收到问卷事件：按 roundId 重查轮次 → 整轮 DTO（轮次不存在则丢弃）
        Box::new(move |kind: &str, payload: Value| {
            let db = db_event.clone();
            let kind = kind.to_string();
            Box::pin(async move {
                let round_id = payload.get("roundId").and_then(|v| v.as_i64())?;
                let round =
                    crate::shared::models::questionnaire_round::Entity::find_by_id(round_id)
                        .filter(
                            crate::shared::models::questionnaire_round::Column::ProjectId
                                .eq(project_id),
                        )
                        .one(&db)
                        .await
                        .ok()
                        .flatten()?;
                match crate::gateway::api::questionnaire::assemble_round(&db, &round).await {
                    Ok(dto) => {
                        let data = serde_json::to_string(&dto).ok()?;
                        Some(Ok(Event::default().event(kind).data(data)))
                    }
                    Err((_, msg)) => {
                        tracing::warn!(round_id, error = %msg, "问卷 SSE 整轮组装失败");
                        None
                    }
                }
            }) as futures::future::BoxFuture<'static, Option<Result<Event, Infallible>>>
        }),
        // 重连后重发 collecting 轮快照（同回放段逻辑）
        Box::new(move || {
            let db = db_reconnect.clone();
            Box::pin(async move {
                let mut out = Vec::new();
                if let Ok(rounds) = crate::shared::models::questionnaire_round::Entity::find()
                    .filter(
                        crate::shared::models::questionnaire_round::Column::ProjectId
                            .eq(project_id),
                    )
                    .filter(
                        crate::shared::models::questionnaire_round::Column::Status.eq(
                            crate::shared::models::questionnaire_round::RoundStatus::Collecting,
                        ),
                    )
                    .order_by_asc(crate::shared::models::questionnaire_round::Column::CreatedAt)
                    .all(&db)
                    .await
                {
                    for round in &rounds {
                        if let Ok(dto) =
                            crate::gateway::api::questionnaire::assemble_round(&db, round).await
                            && let Ok(data) = serde_json::to_string(&dto)
                        {
                            out.push(Ok(Event::default()
                                .event(EV_QUESTIONNAIRE_UPDATED)
                                .data(data)));
                        }
                    }
                }
                out
            }) as futures::future::BoxFuture<'static, Vec<Result<Event, Infallible>>>
        }),
    );

    let stream = futures::stream::iter(replay).chain(ReceiverStream::new(rx));
    Ok(Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    ))
}

/// GET /api/mobile/projects/{id}/stream/questions：题卡信号 SSE（ADR-018 决策 5
/// 单通道修订）
///
/// 回放段为空；实时段只监听 question_cards_changed 信号，原样转发空 payload
/// 事件（不重查题卡表，gateway 薄边界零 DB 查询）。客户端收到信号或重连成功
/// 后重拉 GET /interview/questions 重建视图（数据唯一真源是 GET 历史接口）。
pub async fn question_card_stream(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Sse<impl futures::Stream<Item = Result<Event, Infallible>>>, (StatusCode, String)> {
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(64);

    let pool = state.db.get_postgres_connection_pool().clone();
    spawn_fde_listener(
        pool,
        project_id,
        tx,
        &[EV_QUESTION_CARDS_CHANGED],
        // 信号事件：固定空 payload 直通，不经 DB（客户端不解析 payload）
        Box::new(move |kind: &str, _payload: Value| {
            let ev = Event::default().event(kind).data("{}");
            Box::pin(async move { Some(Ok(ev)) })
                as futures::future::BoxFuture<'static, Option<Result<Event, Infallible>>>
        }),
        // 重连回调不再重发队列（回放段恒空），客户端 onopen 重拉 GET 兜底
        Box::new(move || {
            Box::pin(async move { Vec::new() })
                as futures::future::BoxFuture<'static, Vec<Result<Event, Infallible>>>
        }),
    );

    let stream = ReceiverStream::new(rx);
    Ok(Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    ))
}

/// 通用 fde_events 监听后台任务（主 stream 与问卷专用流共用的循环体，原
/// stream() 内联代码抽出——重连退避 / 断开归还 / 过滤逻辑单点实现）。
///
/// 连接失败退避重连、recv 失败重连、按 project_id 过滤、按 kinds 白名单过滤、
/// 客户端断开退出归还连接；事件原文经 on_event(kind, payload) 回调交由调用方
/// 加工后发送（返回 None 丢弃）；重连成功后调用 on_reconnect（各自补发逻辑）。
fn spawn_fde_listener(
    pool: sqlx::PgPool,
    project_id: i64,
    tx: mpsc::Sender<Result<Event, Infallible>>,
    kinds: &'static [&'static str],
    on_event: impl Fn(
        &str,
        Value,
    ) -> futures::future::BoxFuture<'static, Option<Result<Event, Infallible>>>
    + Send
    + 'static,
    on_reconnect: impl Fn() -> futures::future::BoxFuture<'static, Vec<Result<Event, Infallible>>>
    + Send
    + 'static,
) {
    tokio::spawn(async move {
        let mut backoff = Duration::from_secs(1);
        loop {
            // 连接 + LISTEN：失败退避重试（客户端断开则退出）
            let mut listener = loop {
                tokio::select! {
                    _ = tx.closed() => return,
                    r = sqlx::postgres::PgListener::connect_with(&pool) => match r {
                        Ok(mut l) => match l.listen("fde_events").await {
                            Ok(()) => break l,
                            Err(e) => tracing::warn!(error = %e, backoff_ms = backoff.as_millis() as u64, "PgListener listen 失败，退避重试"),
                        },
                        Err(e) => tracing::warn!(error = %e, backoff_ms = backoff.as_millis() as u64, "PgListener 连接失败，退避重试"),
                    },
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(15));
            };
            backoff = Duration::from_secs(1);

            // 事件消费循环：recv 失败（连接僵尸/断开）→ 跳出重连
            loop {
                tokio::select! {
                    _ = tx.closed() => return, // 客户端断开：退出并归还连接
                    r = listener.recv() => match r {
                        Ok(notification) => {
                            // 信封：{projectId, kind, payload}
                            let raw = notification.payload();
                            let Ok(envelope) = serde_json::from_str::<Value>(raw) else {
                                continue;
                            };
                            let pid = envelope.get("projectId").and_then(|v| v.as_i64());
                            if pid != Some(project_id) {
                                continue;
                            }
                            let kind = envelope
                                .get("kind")
                                .and_then(|v| v.as_str())
                                .unwrap_or("unknown");
                            // 契约事件名白名单（未知种类丢弃）
                            if !kinds.contains(&kind) {
                                continue;
                            }
                            let payload = envelope.get("payload").cloned().unwrap_or(json!({}));
                            let event = on_event(kind, payload).await;
                            if let Some(Ok(ev)) = event
                                && tx.send(Ok(ev)).await.is_err() {
                                    // 客户端断开，退出监听
                                    return;
                                }
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "PgListener recv 失败，尝试重连");
                            break;
                        }
                    }
                }
            }

            // 重连成功后补发（各自补发逻辑：主流重发 run 状态，问卷流重发 collecting 快照）
            for ev in on_reconnect().await {
                if tx.send(ev).await.is_err() {
                    return;
                }
            }
        }
    });
}
