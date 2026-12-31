//! 问卷条目闭合 + 轮次自动收口领域服务（ADR-017 决策 3/4）
//!
//! 条目级闭合的唯一写入口：gateway 答卷提交（source=user）与
//! questionnaire_answer 代答工具（source=meeting）共用。整卷 all-or-nothing
//! 模式废除——允许部分条目提交、禁止覆盖已终态条目（一次闭合永久生效，
//! 后到提交不得篡改先到答案）、全部条目终态时轮次自动转 submitted。
//!
//! 领域服务只管状态机（可单测）：闭合后是否联动（Resume/延续 run）、通知谁，
//! 是调用方职责（gateway 有联动、工具无联动），本模块不做 NOTIFY。

use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set, TransactionTrait,
};

use crate::shared::models::base::now_millis;
use crate::shared::models::questionnaire_item::{
    ActiveModel as ItemActive, Column as ItemColumn, Entity as ItemEntity, ItemStatus,
    Model as ItemModel,
};
use crate::shared::models::questionnaire_round::{
    ActiveModel as RoundActive, Column as RoundColumn, Entity as RoundEntity, Model as RoundModel,
    RoundStatus,
};

/// 答案来源（ADR-017 决策 3：模型提取答案必须与用户答案可区分）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerSource {
    User,
    Meeting,
}

impl AnswerSource {
    /// 数据库存储字符串（questionnaire_items.answer_source 列）
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Meeting => "meeting",
        }
    }
}

/// 单条闭合指令
#[derive(Debug, Clone)]
pub struct ItemClosure {
    pub question_key: String,
    /// None = 跳过（仅 User 来源允许；Meeting 来源必须给答案）
    pub answer: Option<String>,
    pub skip: bool,
    pub source: AnswerSource,
    /// 回显文本（display_answer 落库值）：User 来源传用户提交原文（映射前的
    /// 人话答案）；None 时领域服务回退 answer 本身
    pub display_answer: Option<String>,
    /// 答卷附言（answer_text 落库值）：User 来源透传提交附言，Meeting 来源 None
    pub note: Option<String>,
}

/// 闭合结果
#[derive(Debug)]
pub struct ClosureOutcome {
    /// 本次实际闭合条数
    pub closed_count: usize,
    /// 闭合后轮次是否已全部条目终态并自动转 submitted
    pub round_closed: bool,
    /// 闭合后全轮条目最新快照（含本轮未触达的先前闭合条目）——调用方构造
    /// decisions / 计算进度直接消费，免去二次查询
    pub items: Vec<ItemModel>,
}

/// 闭合失败（调用方需按类映射 HTTP 状态码 / 模型可读文本，thiserror 定义）
#[derive(Debug, thiserror::Error)]
pub enum CloseItemsError {
    #[error("问卷轮次 {0} 不存在")]
    RoundNotFound(i64),
    #[error("问卷轮次不可提交（当前状态：{0}）")]
    RoundNotCollecting(String),
    /// 已终态条目拒绝闭合（附 key 清单：一次闭合永久生效，后到提交不得篡改）
    #[error("以下条目已闭合，不可重复提交：{}", keys.join("、"))]
    TerminalItems { keys: Vec<String> },
    /// question_key 不在该轮条目内（附 key 清单：与 RoundNotFound 区分，避免误导）
    #[error("以下条目在该问卷轮中不存在：{}", keys.join("、"))]
    UnknownKeys { keys: Vec<String> },
    /// Meeting 来源必须给答案（模型代答不允许 skip/空答案）
    #[error("会议代答条目缺少答案：{}", keys.join("、"))]
    MeetingAnswerMissing { keys: Vec<String> },
    #[error("数据库错误: {0}")]
    Internal(#[from] sea_orm::DbErr),
}

impl CloseItemsError {
    /// 已终态条目 key 清单（调用方组装模型可读文本 / 测试断言用）
    pub fn terminal_keys(&self) -> Option<&[String]> {
        match self {
            Self::TerminalItems { keys } => Some(keys),
            _ => None,
        }
    }
}

/// 条目闭合 + 轮次自动收口（单一事务）。
///
/// 校验链：round 存在且属于 project → status == collecting → 每个 question_key
/// 存在且当前 status == unanswered（终态条目拒绝闭合；预校验快速失败 + 事务内
/// round/items 行锁下权威复检，并发提交串行化）→ Meeting 来源条目必须
/// 给答案 → 逐条写 status/answer/display_answer/answer_source/answer_text/
/// answered_at（skip 条目 answer=None、source=User）→ 全部条目 status ∈
/// {answered, skipped} 时 round=submitted + submitted_at（同事务）。
pub async fn close_items(
    db: &DatabaseConnection,
    project_id: i64,
    round_id: i64,
    closures: &[ItemClosure],
) -> Result<ClosureOutcome, CloseItemsError> {
    // 1. 轮次存在且属于该项目
    let round = RoundEntity::find_by_id(round_id)
        .one(db)
        .await?
        .filter(|r| r.project_id == project_id)
        .ok_or(CloseItemsError::RoundNotFound(round_id))?;
    // 2. 轮次必须收集中
    if round.status != RoundStatus::Collecting {
        return Err(CloseItemsError::RoundNotCollecting(
            round.status.as_str().to_string(),
        ));
    }

    // 3. 指令集预校验：Meeting 来源必须给答案（skip/空白答案拒绝）
    let mut meeting_missing: Vec<String> = Vec::new();
    for c in closures {
        let blank = c
            .answer
            .as_deref()
            .map(str::trim)
            .map(str::is_empty)
            .unwrap_or(true);
        if c.source == AnswerSource::Meeting && (c.skip || blank) {
            meeting_missing.push(c.question_key.clone());
        }
    }
    if !meeting_missing.is_empty() {
        return Err(CloseItemsError::MeetingAnswerMissing {
            keys: meeting_missing,
        });
    }

    // 4. 预校验（快速失败，错误信息友好）：key 存在 + 终态拒绝——权威复检
    //    在事务内行锁下进行（步骤 5），防并发提交越过预校验互相覆盖
    let items = items_of_round(db, round_id).await?;
    check_items_closeable(&items, closures)?;

    // 5. 单事务写：round → items 固定加锁顺序（FOR UPDATE 行锁）下复检并逐条
    //    闭合。并发提交（前端 + 安卓同轮）在锁上串行化：后到事务复检处看到
    //    先到闭合结果 → TerminalItems 拒绝，杜绝"预校验后互相覆盖"的 TOCTOU
    //    窗口（一次闭合永久生效的并发防线）；轮次收口判定同在锁内，双收口竞态消除。
    let now = now_millis();
    let tx = db.begin().await?;
    let round = RoundEntity::find_by_id(round_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .filter(|r| r.project_id == project_id)
        .ok_or(CloseItemsError::RoundNotFound(round_id))?;
    if round.status != RoundStatus::Collecting {
        return Err(CloseItemsError::RoundNotCollecting(
            round.status.as_str().to_string(),
        ));
    }
    let items = ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(round_id))
        .order_by_asc(ItemColumn::SortOrder)
        .order_by_asc(ItemColumn::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;
    check_items_closeable(&items, closures)?;

    let by_key: std::collections::HashMap<&str, &ItemModel> =
        items.iter().map(|i| (i.question_key.as_str(), i)).collect();
    for c in closures {
        let Some(item) = by_key.get(c.question_key.as_str()) else {
            continue;
        };
        let (status, answer, display, source) = if c.skip {
            (
                ItemStatus::Skipped,
                None,
                None,
                AnswerSource::User.as_str().to_string(),
            )
        } else {
            let answer = c.answer.clone().unwrap_or_default();
            let display = c.display_answer.clone().unwrap_or_else(|| answer.clone());
            (
                ItemStatus::Answered,
                Some(answer),
                Some(display),
                c.source.as_str().to_string(),
            )
        };
        ItemActive {
            id: Set(item.id),
            status: Set(status),
            answer: Set(answer),
            answer_text: Set(c.note.clone()),
            display_answer: Set(display),
            answer_source: Set(Some(source)),
            answered_at: Set(Some(now)),
            ..Default::default()
        }
        .update(&tx)
        .await?;
    }

    // 轮次自动收口：全部条目终态（本批闭合后仍 unanswered 的条目数为 0）→ submitted
    let closed_keys: std::collections::HashSet<&str> =
        closures.iter().map(|c| c.question_key.as_str()).collect();
    let remaining = items
        .iter()
        .filter(|i| {
            i.status == ItemStatus::Unanswered && !closed_keys.contains(i.question_key.as_str())
        })
        .count() as i64;
    let round_closed = remaining == 0 && !closures.is_empty();
    if round_closed {
        RoundActive {
            id: Set(round.id),
            status: Set(RoundStatus::Submitted),
            submitted_at: Set(Some(now)),
            ..Default::default()
        }
        .update(&tx)
        .await?;
    }
    tx.commit().await?;

    // 6. 回读全轮条目（终态后的最新快照，调用方 decisions/进度直接消费）
    let fresh = items_of_round(db, round_id).await?;
    Ok(ClosureOutcome {
        closed_count: closed_keys.len(),
        round_closed,
        items: fresh,
    })
}

/// 闭合前条目校验（key 存在 + 终态拒绝）：预校验与事务内复检共用同一逻辑
fn check_items_closeable(
    items: &[ItemModel],
    closures: &[ItemClosure],
) -> Result<(), CloseItemsError> {
    let by_key: std::collections::HashMap<&str, &ItemModel> =
        items.iter().map(|i| (i.question_key.as_str(), i)).collect();
    let mut unknown: Vec<String> = Vec::new();
    let mut terminal: Vec<String> = Vec::new();
    for c in closures {
        match by_key.get(c.question_key.as_str()) {
            None => unknown.push(c.question_key.clone()),
            Some(item) if item.status != ItemStatus::Unanswered => {
                terminal.push(c.question_key.clone())
            }
            Some(_) => {}
        }
    }
    if !unknown.is_empty() {
        return Err(CloseItemsError::UnknownKeys { keys: unknown });
    }
    if !terminal.is_empty() {
        return Err(CloseItemsError::TerminalItems { keys: terminal });
    }
    Ok(())
}

/// 轮内条目（sort_order 升序）
pub async fn items_of_round(
    db: &DatabaseConnection,
    round_id: i64,
) -> Result<Vec<ItemModel>, CloseItemsError> {
    Ok(ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(round_id))
        .order_by_asc(ItemColumn::SortOrder)
        .order_by_asc(ItemColumn::Id)
        .all(db)
        .await?)
}

/// 闭合后轮次进度（answered 口径 = status ∈ {answered, skipped}）
pub fn round_progress_of(items: &[ItemModel]) -> (i64, i64) {
    let answered = items
        .iter()
        .filter(|i| matches!(i.status, ItemStatus::Answered | ItemStatus::Skipped))
        .count() as i64;
    (answered, items.len() as i64)
}

/// 轮次是否属于项目（gateway/mobile 提交入口共用前置校验）
pub async fn round_belonging_to(
    db: &DatabaseConnection,
    project_id: i64,
    round_id: i64,
) -> Result<Option<RoundModel>, CloseItemsError> {
    Ok(RoundEntity::find()
        .filter(RoundColumn::Id.eq(round_id))
        .filter(RoundColumn::ProjectId.eq(project_id))
        .one(db)
        .await?)
}
