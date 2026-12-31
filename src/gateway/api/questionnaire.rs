//! 问卷读侧（列表/详情）+ 写侧答卷提交（gateway 唯一答卷入口，ADR-009）。
//!
//! 读侧不校验轮次状态合法性；写侧（worker 出卷 / 本文件 submit）才是状态机入口。

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde_json::{Value, json};
use std::collections::HashMap;

use crate::gateway::AppState;
use crate::gateway::api::chat::build_decisions;
use crate::shared::events::notify_questionnaire_round;
use crate::shared::models::agent_run;
use crate::shared::models::agent_run_job::JobKind;
use crate::shared::models::base::next_id;
use crate::shared::models::chat_message::{ActiveModel as MsgActive, MessageRole};
use crate::shared::models::project;
use crate::shared::models::questionnaire_item::{
    Column as ItemColumn, Entity as ItemEntity, ItemStatus, Model as ItemModel,
};
use crate::shared::models::questionnaire_round::{
    ActiveModel as RoundActive, Column as RoundColumn, Entity as RoundEntity, Model as RoundModel,
    RoundStatus,
};
use crate::shared::questionnaire_domain::{
    AnswerSource, CloseItemsError, ItemClosure, close_items, round_belonging_to, round_progress_of,
};
use crate::shared::queue::NewJob;
use crate::shared::schema::api::{
    QuestionnaireItemOut, QuestionnaireProgressOut, QuestionnaireRoundOut, SubmitAck,
    SubmitAnswersIn,
};

/// GET /api/projects/{id}/questionnaires：轮次列表（created_at 降序）+ 各轮 items（sort_order 升序）+ progress
///
/// 兜底告警：最新 run 为 waiting 但无任何 collecting 轮（出卷窗口异常残留）时结构化告警，
/// 提示人工排查——正常路径已被 worker"先出卷后 complete"时序自愈，此处仅作观测兜底。
pub async fn list_questionnaires(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<Vec<QuestionnaireRoundOut>>, (StatusCode, String)> {
    ensure_project(&state, project_id).await?;

    let rounds = RoundEntity::find()
        .filter(RoundColumn::ProjectId.eq(project_id))
        .order_by_desc(RoundColumn::CreatedAt)
        .order_by_desc(RoundColumn::Id)
        .all(&state.db)
        .await
        .map_err(internal_error)?;

    // 出卷窗口兜底观测：waiting run 无任何 collecting 轮
    if let Ok(Some(run)) = latest_run(&state, project_id).await
        && run.status == "waiting"
        && !rounds.iter().any(|r| r.status == RoundStatus::Collecting)
    {
        tracing::warn!(
            run_id = run.id,
            batch = run.batch,
            "waiting run 无 collecting 问卷轮次（出卷窗口异常残留），请人工排查"
        );
    }

    let mut out = Vec::with_capacity(rounds.len());
    for round in &rounds {
        out.push(assemble_round(&state.db, round).await?);
    }
    Ok(Json(out))
}

/// GET /api/projects/{id}/questionnaires/{round_id}：单轮详情（含 items + progress）
/// 404：项目或轮次不存在；轮次不属于该项目 → 404
pub async fn get_questionnaire(
    State(state): State<AppState>,
    Path((project_id, round_id)): Path<(i64, i64)>,
) -> Result<Json<QuestionnaireRoundOut>, (StatusCode, String)> {
    ensure_project(&state, project_id).await?;
    let round = RoundEntity::find_by_id(round_id)
        .one(&state.db)
        .await
        .map_err(internal_error)?
        .filter(|r| r.project_id == project_id)
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("问卷轮次 {round_id} 不存在")))?;
    Ok(Json(assemble_round(&state.db, &round).await?))
}

/// POST /api/projects/{id}/questionnaires/{round_id}/submit：答卷提交（条目级，ADR-017）
///
/// 校验链（先状态后内容，409 优先于 400）→ 构造 ItemClosure 委托
/// questionnaire_domain::close_items（shared 单一写入口，事务内闭合条目 +
/// 全终态自动收口）→ roundClosed 时走既有双桥梁联动（decisions Resume /
/// 延续 run Start），否则仅 NOTIFY。消息表不写 answer 块（G4）。
///
/// 条目级语义：允许部分条目提交（缺失不再报错）；已终态条目出现在提交集
/// → 400（一次闭合永久生效，禁止覆盖）；全部条目终态时轮次自动 submitted。
///
/// 联动模式（ADR-010，仅 roundClosed 时触发）：
/// - 最新 run waiting 且轮次挂起调用 ⊆ run.state.suspendedCalls → decisions Resume 注入
/// - 否则（无 run / run 已收口 / 挂起集已变化）→ 延续 run Start：问卷结论构造为
///   用户输入落库（对话投影，真源仍是问卷表），新 run 经项目历史继承上下文
pub async fn submit_answers(
    State(state): State<AppState>,
    Path((project_id, round_id)): Path<(i64, i64)>,
    Json(mut input): Json<SubmitAnswersIn>,
) -> Result<(StatusCode, Json<SubmitAck>), (StatusCode, String)> {
    // 1. 项目存在；轮次存在且属于该项目
    ensure_project(&state, project_id).await?;
    let round = round_belonging_to(&state.db, project_id, round_id)
        .await
        .map_err(internal_error)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("问卷轮次 {round_id} 不存在")))?;
    // 2. 轮次必须处于收集中
    if round.status != RoundStatus::Collecting {
        return Err((
            StatusCode::CONFLICT,
            format!("问卷轮次不可提交（当前状态：{}）", round.status.as_str()),
        ));
    }
    // 3. 联动模式判定（ADR-010 启停控制）：最新 run waiting 且轮次挂起调用 ⊆
    //    run.state.suspendedCalls → Resume 注入；否则走延续 run Start
    let latest = latest_run(&state, project_id).await?;
    let round_ids = json_str_array(&round.tool_use_ids);
    let resume_run = latest.clone().and_then(|run| {
        if run.status == "waiting" {
            let suspended_ids = suspended_tool_use_ids(run.state.as_ref());
            if round_ids.iter().all(|id| suspended_ids.contains(id)) {
                return Some(run);
            }
        }
        None
    });
    // 4. 轮内条目
    let items = ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(round.id))
        .order_by_asc(ItemColumn::SortOrder)
        .order_by_asc(ItemColumn::Id)
        .all(&state.db)
        .await
        .map_err(internal_error)?;
    // 5. 校验链：answers 非空；question_key 无重复；keys ⊆ 轮内 keys
    //    （缺失不再要求——条目级语义核心）；非 skip 答案非空白；
    //    已终态条目出现于提交集 → 400（附 key 清单）
    if input.answers.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "answers 不能为空".to_string()));
    }
    let mut seen_keys: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for a in &input.answers {
        if !seen_keys.insert(a.question_key.as_str()) {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("答案重复：{}", a.question_key),
            ));
        }
    }
    let item_keys: std::collections::HashSet<&str> =
        items.iter().map(|i| i.question_key.as_str()).collect();
    let extra: Vec<String> = input
        .answers
        .iter()
        .map(|a| a.question_key.as_str())
        .filter(|k| !item_keys.contains(*k))
        .map(|k| k.to_string())
        .collect();
    if !extra.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("答案包含不存在的条目：{:?}", extra),
        ));
    }
    if let Some(a) = input
        .answers
        .iter()
        .find(|a| !a.skip && a.answer.trim().is_empty())
    {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("问题 {} 的答案不能为空（跳过请显式 skip）", a.question_key),
        ));
    }
    let terminal: Vec<String> = input
        .answers
        .iter()
        .filter(|a| {
            items
                .iter()
                .any(|i| i.question_key == a.question_key && i.status != ItemStatus::Unanswered)
        })
        .map(|a| a.question_key.clone())
        .collect();
    if !terminal.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("以下条目已闭合，不可重复提交：{:?}", terminal),
        ));
    }
    // 6. 下标直映射（ADR-016 决策 3，提交单一收口点）：把人话答案就地映射回
    // 原版选项文本——下游三处消费（items 写列 / decisions / 对话投影）零改动
    // 拿到专业版；display_answer 存用户提交原文（回显真源）。命中判定精确等值
    // display_options，不引入模糊匹配（歧义交给自由输入透传路径）。
    let mut display_by_key: HashMap<&str, String> = HashMap::new();
    for item in &items {
        let Some(a) = input
            .answers
            .iter_mut()
            .find(|a| a.question_key == item.question_key && !a.skip)
        else {
            continue;
        };
        let (mapped, display) = map_answer_to_original(item, &a.answer);
        a.answer = mapped;
        display_by_key.insert(item.question_key.as_str(), display);
    }
    // 7. 构造闭合指令（source=User，skip 条目 answer=None）→ 委托领域服务
    //    （事务内闭合条目 + 全终态自动收口）
    let closures: Vec<ItemClosure> = input
        .answers
        .iter()
        .map(|a| ItemClosure {
            question_key: a.question_key.clone(),
            answer: if a.skip { None } else { Some(a.answer.clone()) },
            skip: a.skip,
            source: AnswerSource::User,
            display_answer: if a.skip {
                None
            } else {
                Some(
                    display_by_key
                        .get(a.question_key.as_str())
                        .cloned()
                        .unwrap_or_else(|| a.answer.clone()),
                )
            },
            note: input.text.clone(),
        })
        .collect();
    let outcome = close_items(&state.db, project_id, round.id, &closures)
        .await
        .map_err(close_err_to_http)?;

    // 8. roundClosed == false：仅 NOTIFY（进度刷新），不入队、不动 run
    let (answered, total) = round_progress_of(&outcome.items);
    if !outcome.round_closed {
        notify_questionnaire_round(
            &state.db,
            project_id,
            round.id,
            "collecting",
            answered,
            total,
        )
        .await
        .map_err(internal_error)?;
        tracing::info!(
            project_id,
            round_id = round.id,
            closed = outcome.closed_count,
            "答卷部分提交（轮次未收口）"
        );
        return Ok((
            StatusCode::ACCEPTED,
            Json(SubmitAck {
                round_id: round.id,
                job_id: 0,
                job_kind: "none".to_string(),
                round_closed: false,
            }),
        ));
    }

    // 9. roundClosed == true：双桥梁联动（decisions 构造口径不变：整轮全部条目
    //    ——此刻全轮终态，覆盖完整性与旧整卷一致）
    let pairs: Vec<(String, Option<String>)> = outcome
        .items
        .iter()
        .map(|item| {
            (
                item.question_key.clone(),
                if item.status == ItemStatus::Skipped {
                    None
                } else {
                    item.answer.clone()
                },
            )
        })
        .collect();
    let decisions = match &resume_run {
        Some(run) => {
            let d = build_decisions(run.state.as_ref(), &pairs, Some(round.id))
                .map_err(internal_error)?;
            if d.is_empty() {
                compensate(&state.db, round.id, &closures)
                    .await
                    .map_err(internal_error)?;
                return Err((StatusCode::BAD_REQUEST, "无法定位挂起调用".to_string()));
            }
            Some(d)
        }
        None => None,
    };

    // 入队（只经 queue trait）；payload 透传会话级 LLM 指定（语义同 ChatIn）
    let enqueued = match (&resume_run, decisions) {
        (Some(_), Some(decisions)) => {
            let mut payload = json!({ "decisions": decisions });
            if let Some(obj) = payload.as_object_mut() {
                if let Some(p) = &input.provider {
                    obj.insert("provider".to_string(), json!(p));
                }
                if let Some(m) = &input.model {
                    obj.insert("model".to_string(), json!(m));
                }
            }
            state
                .queue
                .enqueue(NewJob {
                    project_id,
                    kind: JobKind::Resume,
                    payload: Some(payload),
                })
                .await
                .map(|job| (job, JobKind::Resume))
        }
        _ => {
            // ADR-010 启停联动：延续 run——问卷结论构造为用户输入落库
            // （对话投影，真源仍是问卷表），run_id 由 worker 创建 run 行后回填
            let batch = latest.as_ref().map(|r| r.batch + 1).unwrap_or(1);
            let content = round_answers_content(&outcome.items, input.text.as_deref());
            let msg = MsgActive {
                id: Set(next_id()),
                project_id: Set(project_id),
                role: Set(MessageRole::User),
                content: Set(json!([{ "type": "text", "text": content }])),
                run_id: Set(None),
                batch: Set(Some(batch)),
                turn: Set(None),
                created_at: Set(crate::shared::models::base::now_millis()),
            };
            msg.insert(&state.db).await.map_err(internal_error)?;
            let mut payload = json!({ "content": content, "batch": batch });
            if let Some(obj) = payload.as_object_mut() {
                if let Some(p) = &input.provider {
                    obj.insert("provider".to_string(), json!(p));
                }
                if let Some(m) = &input.model {
                    obj.insert("model".to_string(), json!(m));
                }
            }
            state
                .queue
                .enqueue(NewJob {
                    project_id,
                    kind: JobKind::Start,
                    payload: Some(payload),
                })
                .await
                .map(|job| (job, JobKind::Start))
        }
    };
    let (job, job_kind) = match enqueued {
        Ok(ok) => ok,
        Err(e) => {
            // 入队失败补偿：round 回退 collecting + 本批闭合条目回退 unanswered
            //（先前批次的闭合保持，前端可重新提交本批）→ 500
            tracing::warn!(round_id = round.id, error = %e, "联动入队失败，回退轮次状态");
            compensate(&state.db, round.id, &closures)
                .await
                .map_err(internal_error)?;
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("入队失败，请重试: {e}"),
            ));
        }
    };

    notify_questionnaire_round(
        &state.db,
        project_id,
        round.id,
        "submitted",
        answered,
        total,
    )
    .await
    .map_err(internal_error)?;

    tracing::info!(project_id, round_id = round.id, job_id = job.id, kind = ?job_kind, "答卷已提交并拉起对话联动");

    // 定稿确认卷（ADR-011/015 修订）：提交即受理，闭合改由模型在联动 run 内调用
    // baseline_seal 工具执行（工具内联完整性审计，定稿权由工具前置校验"确认卷已
    // 提交"保住）。提交路径不再做 seal 判定——判定收口单一化到闭合触发点。

    Ok((
        StatusCode::ACCEPTED,
        Json(SubmitAck {
            round_id: round.id,
            job_id: job.id,
            job_kind: job_kind.as_str().to_string(),
            round_closed: true,
        }),
    ))
}

/// 领域服务错误 → HTTP 状态码映射（404 轮次不存在 / 409 状态冲突 / 400 内容错误 / 500 内部）
fn close_err_to_http(e: CloseItemsError) -> (StatusCode, String) {
    match &e {
        CloseItemsError::RoundNotFound(_) => (StatusCode::NOT_FOUND, e.to_string()),
        CloseItemsError::RoundNotCollecting(_) => (StatusCode::CONFLICT, e.to_string()),
        CloseItemsError::TerminalItems { .. }
        | CloseItemsError::UnknownKeys { .. }
        | CloseItemsError::MeetingAnswerMissing { .. } => (StatusCode::BAD_REQUEST, e.to_string()),
        CloseItemsError::Internal(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("服务内部错误: {e}"),
        ),
    }
}

/// 入队失败补偿：round 回退 collecting + 本批闭合条目回退 unanswered（先前批次
/// 的闭合保持——条目级语义下只有回退本批才能让前端重新提交）。
async fn compensate(
    db: &sea_orm::DatabaseConnection,
    round_id: i64,
    closures: &[ItemClosure],
) -> anyhow::Result<()> {
    RoundActive {
        id: Set(round_id),
        status: Set(RoundStatus::Collecting),
        submitted_at: Set(None),
        ..Default::default()
    }
    .update(db)
    .await?;
    let keys: Vec<String> = closures.iter().map(|c| c.question_key.clone()).collect();
    ItemEntity::update_many()
        .col_expr(ItemColumn::Status, Expr::value("unanswered"))
        .col_expr(ItemColumn::Answer, Expr::value(Option::<String>::None))
        .col_expr(ItemColumn::AnswerText, Expr::value(Option::<String>::None))
        .col_expr(
            ItemColumn::DisplayAnswer,
            Expr::value(Option::<String>::None),
        )
        .col_expr(
            ItemColumn::AnswerSource,
            Expr::value(Option::<String>::None),
        )
        .col_expr(ItemColumn::AnsweredAt, Expr::value(Option::<i64>::None))
        .filter(ItemColumn::RoundId.eq(round_id))
        .filter(ItemColumn::QuestionKey.is_in(keys))
        .exec(db)
        .await?;
    Ok(())
}

// ── 内部辅助 ──

/// 提交答案 → (落库 answer, 回显 display_answer)。
/// 规则（ADR-016 决策 3）：答案片段在 display_options 中命中下标 i 且 i 落在
/// 原版 options 范围内 → 落原版 options[i]（专业答案）；命中逃生选项（i 超出
/// 原版范围）或未命中（自由输入）→ 原样透传；item 无 display_options
/// （旧轮/回退轮）→ 原样透传。多选答案按「、」拆分逐片段映射后重组
/// （与前端提交拼接格式一致），选项片段与自由输入片段可混合。
fn map_answer_to_original(item: &ItemModel, submitted: &str) -> (String, String) {
    let display = submitted.to_string();
    let Some(disp_arr) = item
        .display_options
        .as_ref()
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>())
    else {
        return (display.clone(), display);
    };
    let orig: Vec<&str> = item
        .options
        .as_ref()
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    let mapped: Vec<String> = submitted
        .split('、')
        .map(|part| {
            let trimmed = part.trim();
            match disp_arr.iter().position(|o| *o == trimmed) {
                Some(i) if i < orig.len() => orig[i].to_string(),
                _ => trimmed.to_string(),
            }
        })
        .collect();
    (mapped.join("、"), display)
}

/// 轮次答卷 → 延续 run 的用户输入文本（ADR-010 启停联动）。
/// 语义为问卷结论的"对话投影"（真源仍是问卷表，不违 G4），保证延续 run
/// 上下文零丢失：每题一行"问题：答案"（skip 题"（用户跳过）"），附言随附。
/// 联动仅在 roundClosed 时触发，items 即全轮终态条目（覆盖完整性与旧整卷一致）。
fn round_answers_content(items: &[ItemModel], text: Option<&str>) -> String {
    let mut lines = vec!["用户通过问卷提交了此前问题的回答，请结合以下结论继续：".to_string()];
    for item in items {
        if item.status == ItemStatus::Skipped {
            lines.push(format!("- {}：（用户跳过）", item.question));
        } else if let Some(a) = &item.answer {
            lines.push(format!("- {}：{}", item.question, a));
        }
    }
    if let Some(t) = text.map(str::trim).filter(|t| !t.is_empty()) {
        lines.push(format!("附言：{t}"));
    }
    lines.join("\n")
}

/// 轮次 + items → DTO（含 progress 现算：answered = status ∈ {answered, skipped}）
pub(crate) async fn assemble_round(
    db: &DatabaseConnection,
    round: &RoundModel,
) -> Result<QuestionnaireRoundOut, (StatusCode, String)> {
    let items = ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(round.id))
        .order_by_asc(ItemColumn::SortOrder)
        .order_by_asc(ItemColumn::Id)
        .all(db)
        .await
        .map_err(internal_error)?;
    let answered = items
        .iter()
        .filter(|i| matches!(i.status, ItemStatus::Answered | ItemStatus::Skipped))
        .count() as i64;
    let total = items.len() as i64;
    Ok(QuestionnaireRoundOut {
        id: round.id,
        run_id: round.run_id,
        batch: round.batch,
        turn: round.turn,
        summary: round.summary.clone(),
        status: round.status.as_str().to_string(),
        progress: QuestionnaireProgressOut { answered, total },
        items: items.iter().map(to_item_out).collect(),
        created_at: round.created_at,
        submitted_at: round.submitted_at,
    })
}

/// 实体 → DTO
fn to_item_out(m: &ItemModel) -> QuestionnaireItemOut {
    QuestionnaireItemOut {
        id: m.id,
        question_key: m.question_key.clone(),
        sort_order: m.sort_order,
        question: m.question.clone(),
        options: m.options.clone(),
        multi_select: m.multi_select,
        answer: m.answer.clone(),
        answer_text: m.answer_text.clone(),
        display_question: m.display_question.clone(),
        display_options: m.display_options.clone(),
        display_answer: m.display_answer.clone(),
        answer_source: m.answer_source.clone(),
        status: m.status.as_str().to_string(),
        created_at: m.created_at,
        answered_at: m.answered_at,
    }
}

/// run.state.suspendedCalls 的 toolUseId 集合
fn suspended_tool_use_ids(state: Option<&Value>) -> Vec<String> {
    state
        .and_then(|s| s.get("suspendedCalls"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|sc| {
                    sc.get("toolUseId")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// JSON 数组 → 字符串数组（异常结构按空集处理）
fn json_str_array(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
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

/// 确认项目存在
async fn ensure_project(state: &AppState, project_id: i64) -> Result<(), (StatusCode, String)> {
    project::Entity::find_by_id(project_id)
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
