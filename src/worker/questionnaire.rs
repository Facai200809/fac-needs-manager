//! 问卷写侧领域逻辑（worker 唯一问卷写入口）：出卷（幂等）/ 同 run 取代 / run 收口作废。
//!
//! run.state.suspendedCalls 仍保留（checkpoint 契约不动），问卷表是其"面向人"的
//! 展开副本 + 溯源真源（ADR-009）。每次轮次变更 NOTIFY `questionnaire_updated`。
//! 读侧摘要聚合（summarize_answered）同文件维护，见底部。

use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};
use serde_json::Value;

use crate::shared::events::notify_questionnaire_round;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::questionnaire_item::{
    ActiveModel as ItemActive, Column as ItemColumn, Entity as ItemEntity, ItemStatus,
};
use crate::shared::models::questionnaire_round::{
    ActiveModel as RoundActive, Column as RoundColumn, Entity as RoundEntity, RoundPurpose,
    RoundStatus,
};

/// 出卷入参快照（自 SuspendedCall 解析，避免 questionnaire.rs 依赖 agent 模块细节）
#[derive(Clone, Debug)]
pub struct SuspendSnapshot {
    pub tool_use_id: String,
    pub questions: Vec<QuestionDraft>,
    /// ask_user purpose 透传（baseline_seal = 定稿确认卷，ADR-011）
    pub purpose: RoundPurpose,
}

/// 单道题草稿（question_key 缺省回退下标字符串，与前端/答卷协议同规则）
#[derive(Clone, Debug)]
pub struct QuestionDraft {
    pub key: String,
    pub text: String,
    pub options: Option<Vec<String>>,
    pub multi_select: bool,
    /// 人话版题面（翻译者产物；None=回退原版，前端 fallback）
    pub display_text: Option<String>,
    /// 人话版选项（前缀下标对齐原版，末尾可含逃生选项）
    pub display_options: Option<Vec<String>>,
}

/// 挂起出卷入参（收敛 ensure_rounds_on_suspend 参数面）
pub struct SuspendContext<'a> {
    pub project_id: i64,
    pub run_id: i64,
    pub batch: i32,
    pub turn: Option<i32>,
    pub summary: Option<&'a str>,
    /// 本轮聚合用途（runner 按挂起调用算出；baseline_seal = 定稿确认卷）
    pub purpose: RoundPurpose,
}

/// 挂起出卷（幂等）：按 run_id 查既有轮次，存在 tool_use_ids 集合相同的
/// collecting 轮 → 直接返回（job 重试/重放不重复出卷）。
/// ADR-010：问卷独立生命周期——多卷并行 collecting（新卷不取代旧卷），
/// run 收口不作废问卷，轮次仅由用户答卷行为闭合（collecting → submitted）。
///
/// 定稿确认卷（purpose=baseline_seal）落当前活跃基线 id（round.baseline_id），
/// submit 侧按此 id 执行 seal，不解析答卷文本（黑盒不可靠）。
///
/// round 与 items 同事务写（一致性）。
pub async fn ensure_rounds_on_suspend(
    db: &DatabaseConnection,
    ctx: SuspendContext<'_>,
    snapshots: &[SuspendSnapshot],
) -> anyhow::Result<()> {
    let project_id = ctx.project_id;
    let run_id = ctx.run_id;
    let new_ids = snapshot_tool_use_ids(snapshots);
    let existing = RoundEntity::find()
        .filter(RoundColumn::RunId.eq(run_id))
        .all(db)
        .await?;

    // 幂等：同 run 同挂起集合的 collecting 轮已存在 → 重放，不重复出卷
    if existing.iter().any(|r| {
        r.status == RoundStatus::Collecting && tool_use_ids_of(r) == new_ids
    }) {
        return Ok(());
    }

    // 定稿确认卷：落当前活跃基线 id（出卷时模型可能不清楚基线 id）
    let baseline_id = match ctx.purpose {
        RoundPurpose::BaselineSeal => {
            crate::shared::baseline_domain::active_baseline(db, project_id)
                .await?
                .map(|b| b.id)
        }
        RoundPurpose::Ask => None,
    };

    // 新建轮次 + 题目（同事务）
    let now = now_millis();
    let round_id = next_id();
    let tx = db.begin().await?;
    RoundActive {
        id: Set(round_id),
        project_id: Set(project_id),
        run_id: Set(run_id),
        batch: Set(ctx.batch),
        turn: Set(ctx.turn),
        summary: Set(ctx.summary.map(|s| s.to_string())),
        status: Set(RoundStatus::Collecting),
        tool_use_ids: Set(serde_json::to_value(&new_ids)?),
        purpose: Set(ctx.purpose),
        baseline_id: Set(baseline_id),
        created_at: Set(now),
        submitted_at: Set(None),
    }
    .insert(&tx)
    .await?;

    let mut sort_order = 0i32;
    for snap in snapshots {
        for q in &snap.questions {
            ItemActive {
                id: Set(next_id()),
                round_id: Set(round_id),
                project_id: Set(project_id),
                question_key: Set(q.key.clone()),
                sort_order: Set(sort_order),
                question: Set(q.text.clone()),
                options: Set(q.options.as_ref().map(|opts| serde_json::to_value(opts).unwrap_or(Value::Null))),
                multi_select: Set(q.multi_select),
                answer: Set(None),
                answer_text: Set(None),
                status: Set(ItemStatus::Unanswered),
                display_question: Set(q.display_text.clone()),
                display_options: Set(q
                    .display_options
                    .as_ref()
                    .map(|opts| serde_json::to_value(opts).unwrap_or(Value::Null))),
                display_answer: Set(None),
                answer_source: Set(None),
                created_at: Set(now),
                answered_at: Set(None),
            }
            .insert(&tx)
            .await?;
            sort_order += 1;
        }
    }
    tx.commit().await?;

    let total = sort_order as i64;
    notify_questionnaire_round(db, project_id, round_id, "collecting", 0, total).await?;
    Ok(())
}

/// 该 run 是否仍有 collecting 问卷轮（"忽略续跑"收口的自动重挂起判定：
/// 问题未答完则 run 重回 waiting，答卷接口的补答 Resume 随后按常规通道注入）
pub async fn has_collecting_round(
    db: &DatabaseConnection,
    project_id: i64,
    run_id: i64,
) -> anyhow::Result<bool> {
    let count = RoundEntity::find()
        .filter(RoundColumn::ProjectId.eq(project_id))
        .filter(RoundColumn::RunId.eq(run_id))
        .filter(RoundColumn::Status.eq(RoundStatus::Collecting))
        .count(db)
        .await?;
    Ok(count > 0)
}

/// 轮次进度（answered = status ∈ {answered, skipped}，Q4：跳过视为完成）
pub async fn round_progress(
    db: &DatabaseConnection,
    round_id: i64,
) -> anyhow::Result<(i64, i64)> {
    let total = ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(round_id))
        .count(db)
        .await? as i64;
    let answered = ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(round_id))
        .filter(
            ItemColumn::Status
                .is_in([ItemStatus::Answered, ItemStatus::Skipped]),
        )
        .count(db)
        .await? as i64;
    Ok((answered, total))
}

/// 快照集合 → toolUseId 数组（保持挂起顺序）
fn snapshot_tool_use_ids(snapshots: &[SuspendSnapshot]) -> Vec<String> {
    snapshots.iter().map(|s| s.tool_use_id.clone()).collect()
}

/// 轮次行的 tool_use_ids JSON → 字符串数组（异常结构按空集处理）
fn tool_use_ids_of(round: &crate::shared::models::questionnaire_round::Model) -> Vec<String> {
    round
        .tool_use_ids
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// 摘要截断上限（字符数）：问卷轮次可能很多，超出按最近轮次优先保留
/// （旧结论已被新轮次覆盖的概率高）；上限常量化便于调参
pub const SUMMARY_MAX_CHARS: usize = 4000;

/// 截断：按最近轮次优先保留（从尾部向前收集，超限即止），输出仍按时间升序。
/// 首轮即超限：至少保留最近一轮的前缀，保证摘要非空。
fn truncate_sections(sections: Vec<String>, max_chars: usize) -> Option<String> {
    let mut kept: Vec<String> = Vec::new();
    let mut used = 0usize;
    for section in sections.iter().rev() {
        let cost = section.chars().count() + 2; // 轮次间空行分隔符
        if used + cost > max_chars {
            break;
        }
        used += cost;
        kept.push(section.clone());
    }
    kept.reverse();
    if kept.is_empty() {
        let recent = sections
            .last()
            .map(|s| s.chars().take(max_chars).collect::<String>());
        return recent.map(|s| format!("{s}\n\n（更早轮次已截断）"));
    }
    Some(kept.join("\n\n"))
}

/// 聚合已提交问卷为摘要文本（created_at 升序）；无已提交轮次返回 None。
/// 格式：每轮以 "【问卷轮 {round_id}】" 开头（Agent 溯源引用
/// requirement_write sources kind=questionnaire 的 ref_id 来源），每行 "问题：答案"
/// （skipped 记"（用户跳过）"，与 tool_result 注入口径一致），轮次间空行分隔；
/// 超 SUMMARY_MAX_CHARS 按最近轮次优先保留。
pub async fn summarize_answered(
    db: &DatabaseConnection,
    project_id: i64,
) -> anyhow::Result<Option<String>> {
    let rounds = RoundEntity::find()
        .filter(RoundColumn::ProjectId.eq(project_id))
        .filter(RoundColumn::Status.eq(RoundStatus::Submitted))
        .order_by_asc(RoundColumn::CreatedAt)
        .order_by_asc(RoundColumn::Id)
        .all(db)
        .await?;
    if rounds.is_empty() {
        return Ok(None);
    }

    let mut sections = Vec::new();
    for round in &rounds {
        let items = ItemEntity::find()
            .filter(ItemColumn::RoundId.eq(round.id))
            .order_by_asc(ItemColumn::SortOrder)
            .order_by_asc(ItemColumn::Id)
            .all(db)
            .await?;
        let lines: Vec<String> = items
            .iter()
            .map(|item| {
                let answer = match (&item.status, &item.answer) {
                    (ItemStatus::Skipped, _) => "（用户跳过）".to_string(),
                    (_, Some(a)) if !a.is_empty() => a.clone(),
                    _ => "（未回答）".to_string(),
                };
                format!("{}：{}", item.question, answer)
            })
            .collect();
        // 轮次 id 显式标注：roundId 不进摘要则模型无从引用（溯源 ref_id 来源）
        sections.push(format!("【问卷轮 {}】\n{}", round.id, lines.join("\n")));
    }

    Ok(truncate_sections(sections, SUMMARY_MAX_CHARS))
}

/// 聚合 collecting 轮未闭合条目（ADR-017 决策 3 内容通道，与 summarize_answered
/// 同文件同风格维护）。格式：每轮 "【待澄清问卷轮 {round_id}】" 开头（roundId
/// 供 questionnaire_answer 工具调用引用），每条 "问题（key=...）：未答（选项：
/// a / b / c）" / 已答 "问题（key=...）：已答 {answer}" / skipped "（用户跳过）"；
/// 已答条目一并注入（模型知道哪些已闭合，避免重复发问卷）。超 SUMMARY_MAX_CHARS
/// 最近轮次优先；无 collecting 轮返回 None。
pub async fn summarize_open_rounds(
    db: &DatabaseConnection,
    project_id: i64,
) -> anyhow::Result<Option<String>> {
    let rounds = RoundEntity::find()
        .filter(RoundColumn::ProjectId.eq(project_id))
        .filter(RoundColumn::Status.eq(RoundStatus::Collecting))
        .order_by_asc(RoundColumn::CreatedAt)
        .order_by_asc(RoundColumn::Id)
        .all(db)
        .await?;
    if rounds.is_empty() {
        return Ok(None);
    }

    let mut sections = Vec::new();
    for round in &rounds {
        let items = ItemEntity::find()
            .filter(ItemColumn::RoundId.eq(round.id))
            .order_by_asc(ItemColumn::SortOrder)
            .order_by_asc(ItemColumn::Id)
            .all(db)
            .await?;
        let lines: Vec<String> = items
            .iter()
            .map(|item| {
                let key = format!("{}（key={}）", item.question, item.question_key);
                match (&item.status, &item.answer) {
                    (ItemStatus::Skipped, _) => format!("{key}：（用户跳过）"),
                    (ItemStatus::Unanswered, _) => {
                        let options = item
                            .options
                            .as_ref()
                            .and_then(|v| v.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|v| v.as_str())
                                    .collect::<Vec<_>>()
                                    .join(" / ")
                            });
                        match options {
                            Some(o) if !o.is_empty() => format!("{key}：未答（选项：{o}）"),
                            _ => format!("{key}：未答"),
                        }
                    }
                    (_, Some(a)) if !a.is_empty() => format!("{key}：已答 {a}"),
                    _ => format!("{key}：未答"),
                }
            })
            .collect();
        sections.push(format!("【待澄清问卷轮 {}】\n{}", round.id, lines.join("\n")));
    }

    Ok(truncate_sections(sections, SUMMARY_MAX_CHARS))
}
