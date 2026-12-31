//! 审计者（ADR-014 分权流水线的执行体）：独立上下文 LLM 调用 → 解析 → 落库
//!
//! 独立性由"输入不含会话消息"结构性保证：build_audit_prompt 只接受
//! 条目/溯源/已闭合缺口三类输入，函数签名上就没有"历史"参数——比提示词层
//! 约束更硬。审计失败不拖垮主收口（旁路资产，不是主链路）：
//! 解析两次失败 → run_audit 返回 Err，调用方降级。
//!
//! 归属 agent 层（ADR-015 修订）：收口审计（runner）与基线闭合工具内联审计
//! （baseline_seal）两个调用方都在 agent 运行时内，依赖矩阵 worker → agent
//! 要求执行体上移；gateway 仍不触碰本模块。

use std::sync::Arc;

use futures::StreamExt;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder};

use crate::agent::provider::{LlmProvider, LlmResolver, StreamEvent};
use crate::shared::audit_domain::{self, DimensionAudit, GateStatus, parse_audit_json};
use crate::shared::baseline_domain::active_baseline;
use crate::shared::models::completeness_audit::Entity as AuditEntity;
use crate::shared::models::gap_item::{self, STATUS_CLOSED};
use crate::shared::models::requirement::{self, Entity as RequirementEntity};
use crate::shared::models::requirement_source::{self, Entity as SourceEntity};
use crate::shared::schema::chat::{ConversationHistory, Message};

/// 审计执行结果（调用方只关心这两态）
#[derive(Debug)]
pub enum AuditOutcome {
    /// 已落库（audit_id）+ 门禁状态 + 计数（SSE payload 用）
    Recorded {
        audit_id: i64,
        gate: GateStatus,
        closed_count: i32,
        gap_count: i64,
    },
    /// 无 open 基线（或条目为空）——跳过审计，不算失败
    Skipped { reason: String },
}

/// 审计输入的条目行（溯源随行）
pub struct AuditEntry {
    pub id: i64,
    pub title: String,
    pub user_story: String,
    pub acceptance: String,
    pub source_quotes: Vec<String>,
}

/// 审计执行入口（runner 收口审计 / baseline_seal 工具内联审计共用）。
/// 失败语义：审计失败不 fail 主 run（收口路径降级为日志告警；闭合路径
/// 由工具转 error 结果进对话纠偏），缺失的审计表现为 gate=NoAudit 拦定稿。
pub async fn run_audit(
    db: &DatabaseConnection,
    llm: &LlmResolver,
    project_id: i64,
    run_id: i64,
    batch: i32,
    turn: i32,
) -> anyhow::Result<AuditOutcome> {
    // 1. 定位 open 基线（审计 scope）
    let Some(baseline) = active_baseline(db, project_id).await? else {
        return Ok(AuditOutcome::Skipped {
            reason: "无 open 基线".to_string(),
        });
    };

    // 2. 条目集 + 溯源（requirement + requirement_source 两表 join）
    let reqs = RequirementEntity::find()
        .filter(requirement::Column::ProjectId.eq(project_id))
        .filter(requirement::Column::BaselineId.eq(baseline.id))
        .filter(requirement::Column::DeletedAt.is_null())
        .order_by_asc(requirement::Column::CreatedAt)
        .all(db)
        .await?;
    if reqs.is_empty() {
        return Ok(AuditOutcome::Skipped {
            reason: "条目为空".to_string(),
        });
    }
    let sources = SourceEntity::find()
        .filter(requirement_source::Column::RequirementId.is_in(reqs.iter().map(|r| r.id)))
        .all(db)
        .await?;
    let entries: Vec<AuditEntry> = reqs
        .iter()
        .map(|r| AuditEntry {
            id: r.id,
            title: r.title.clone(),
            user_story: r.story.clone(),
            acceptance: r.acceptance_criteria.to_string(),
            source_quotes: sources
                .iter()
                .filter(|s| s.requirement_id == r.id)
                .filter_map(|s| s.quote.clone())
                .filter(|q| !q.is_empty())
                .collect(),
        })
        .collect();

    // 3. 已闭合缺口注入（用户"不做"依据必须可见，否则审计者每轮重判 blank，
    //    登记表永远清不掉）
    let closed_gaps = gap_item::Entity::find()
        .filter(gap_item::Column::ProjectId.eq(project_id))
        .filter(gap_item::Column::BaselineId.eq(baseline.id))
        .filter(gap_item::Column::Status.eq(STATUS_CLOSED))
        .order_by_asc(gap_item::Column::ClosedAt)
        .all(db)
        .await?;

    // 4. 独立上下文 LLM 调用（项目默认模型；审计者不继承会话 LLM 选择）
    let prompt = build_audit_prompt(&entries, &closed_gaps);
    let provider = llm.resolve(None, None).await?;
    let (dims, summary) = audit_with_retry(&provider, &prompt).await?;

    // 5. 校验 + 落库 + 缺口对账（单事务）
    let audit_id = audit_domain::record_audit(
        db,
        project_id,
        Some(baseline.id),
        run_id,
        batch,
        turn,
        &dims,
        &summary,
    )
    .await?;

    // 6. 门禁状态 + 计数（刚落库的记录必为该基线最新 active）
    let audit_row = AuditEntity::find_by_id(audit_id)
        .one(db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("审计记录 {audit_id} 刚落库即查询失败"))?;
    let gate = audit_domain::gate_status(db, project_id, baseline.id).await?;
    let gap_count = match &gate {
        GateStatus::OpenGaps { gaps, .. } => gaps.len() as i64,
        _ => 0,
    };
    Ok(AuditOutcome::Recorded {
        audit_id,
        gate,
        closed_count: audit_row.closed_count,
        gap_count,
    })
}

/// 组装审计者输入（决定独立性的关键函数）：
/// 1. 条目集：id / 标题 / 用户故事 / 验收标准 / 溯源 quote
/// 2. 已闭合缺口（含 close_note——用户"不做"依据必须可见）
/// 3. 七维清单 + 判定规则 + 输出 JSON 契约（维度 key 白名单 / closed 必须给
///    evidenceIds / gap 带建议提问）
///
/// 禁止：注入任何对话历史 / chat_messages / 问卷轮次内容。
pub(crate) fn build_audit_prompt(
    entries: &[AuditEntry],
    closed_gaps: &[gap_item::Model],
) -> String {
    let mut p = String::from(
        "你是需求完整性审计者。对本项目的需求条目集做一次独立完整性审计，\
         判定系统描述在七个维度上的覆盖程度。你与对话过程完全隔离，只能依据下面给到的\
         条目与溯源信息判定，不得假设存在其他上下文。\n\n\
         ## 七维清单（逐维判定，禁止跳维）\n",
    );
    for (key, name, hint) in audit_domain::AUDIT_DIMENSIONS {
        p.push_str(&format!("- {key}（{name}）：{hint}\n"));
    }
    p.push_str(
        "\n## 判定规则\n\
         - closed：该维度已有需求条目覆盖，必须在 evidenceIds 中给出作为证据的条目 id\
         （只能是下方条目清单中的数字 id；产物文档登记不构成覆盖证据）；写不出证据 id \
         最多只能判 partial。\n\
         - partial：有部分条目涉及但不完整，必须在 gaps 中列出缺口。\n\
         - blank：条目集中完全没有该维度的信息（用户从未提及就是 blank，\
         禁止推断为\"应该不需要\"），必须在 gaps 中列出探索缺口。\n\
         - 每个缺口必须带 suggestion：一句可直接发给用户的建议提问（可附快捷选项）。\n\
         - \"本期不做\"属于用户明示的边界：下方\"已闭合缺口\"中用户已给出依据的项\
         视为已解决，不要再次判为 blank 或重复产出同一缺口。\n\n\
         ## 审计纪律（与判定规则同等强制）\n\
         - **一次性全量申报**：对每个 partial/blank 维度，把你识别出的全部缺口\
         在本轮一次列全——下笔前先把该维度判定要点系统过一遍，禁止每次只报一两个、\
         把其余缺口留待\"下轮\"。分批挤牙膏式申报视为失职。\n\
         - **零缺口是合法且常见的结论**：发现 0 个缺口与发现 10 个同等专业。\
         判 closed 就安心写 closed；禁止为了显得严格而制造缺口，禁止把已被条目\
         覆盖的内容强行降级为 partial/blank，禁止反复重挑已闭合缺口。\n\
         - **缺口必须有据**：每个缺口必须指向\"现有条目与溯源原话都无法覆盖的\
         具体信息点\"；能从现有内容合理推出的不算缺口；同一信息点只报一次，\
         禁止换措辞重复申报。\n\n\
         ## 输出 JSON 契约（只输出一个 JSON 对象，不要输出任何其他文字）\n\
         {\"summary\": \"一句话总评\", \"dimensions\": [{\"key\": \"七维 key\", \
         \"status\": \"closed|partial|blank\", \"evidenceIds\": [条目id数字], \
         \"gaps\": [{\"description\": \"缺口描述\", \"suggestion\": \"建议提问\"}]}]}\n\
         dimensions 必须恰好包含全部七个维度。\n\n",
    );

    p.push_str("## 需求条目集\n");
    if entries.is_empty() {
        p.push_str("（无条目）\n");
    }
    for e in entries {
        p.push_str(&format!(
            "- 条目 id {}：{}\n  用户故事：{}\n  验收标准：{}\n",
            e.id, e.title, e.user_story, e.acceptance
        ));
        if !e.source_quotes.is_empty() {
            p.push_str(&format!("  溯源原话：{}\n", e.source_quotes.join(" / ")));
        }
    }
    // 合法证据 ID 白名单（ADR-019 决策 1 修订，防证据幻觉）：证据校验守卫会
    // 拒绝清单外 id——审计模型只能引用下列 id 作为 evidenceIds，守卫兜底强制
    let ids: Vec<String> = entries.iter().map(|e| e.id.to_string()).collect();
    p.push_str(&format!(
        "\n合法证据条目 ID 白名单（evidenceIds 只能引用下列 ID，其余一律无效）：\n[{}]\n\
         证据规则重申：产物登记不构成覆盖证据；引用白名单外 ID 将被校验拒绝并要求重审。\n",
        ids.join(", ")
    ));

    if !closed_gaps.is_empty() {
        p.push_str("\n## 已闭合缺口（用户已给出依据，视为已解决）\n");
        for g in closed_gaps {
            let name = audit_domain::AUDIT_DIMENSIONS
                .iter()
                .find(|(k, _, _)| *k == g.dimension)
                .map(|(_, n, _)| *n)
                .unwrap_or(g.dimension.as_str());
            let note = g.close_note.as_deref().unwrap_or("（无备注）");
            p.push_str(&format!(
                "- [{}][{}] {}\n  用户依据：{}\n",
                g.dimension, name, g.description, note
            ));
        }
    }
    p
}

/// 单次独立调用：累积 TextDelta 直到 End（忽略 ReasoningDelta），返回全文。
/// 流中 Failed 事件 → Err（LLM 失败同样不重试：多半是配额/网络问题，重试无益）。
async fn call_once(provider: &Arc<dyn LlmProvider>, prompt: &str) -> anyhow::Result<String> {
    let mut history = ConversationHistory::new();
    history.push(Message::system(
        "你是需求完整性审计者，只输出一个符合契约的 JSON 对象，不输出任何其他文字。\
         审计纪律：缺口一次性全量申报，零缺口是合法结论，禁止制造缺口或分批挤牙膏。",
    ));
    history.push(Message::user(prompt.to_string()));

    let mut stream = provider.chat_stream(&history, &[]).await?;
    let mut text = String::new();
    while let Some(ev) = stream.next().await {
        match ev {
            StreamEvent::TextDelta(t) => text.push_str(&t),
            StreamEvent::ReasoningDelta(_) => {}
            StreamEvent::End { .. } => break,
            StreamEvent::Failed(e) => anyhow::bail!("审计 LLM 流失败: {e}"),
            StreamEvent::ToolUse(_) => anyhow::bail!("审计调用不应产生工具调用"),
        }
    }
    Ok(text)
}

/// 容忍 markdown fence，提取 JSON 对象文本：取首个 '{' 到最后一个 '}' 之间的内容
fn extract_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end < start {
        return None;
    }
    Some(&text[start..=end])
}

/// 解析审计输出：extract JSON → parse_audit_json。
/// 失败反馈重试一轮（把 parse 错误文本附回重问），仍失败返回 Err。
async fn audit_with_retry(
    provider: &Arc<dyn LlmProvider>,
    prompt: &str,
) -> Result<(Vec<DimensionAudit>, String), anyhow::Error> {
    let mut last_err = String::new();
    for attempt in 0..2 {
        let text = if attempt == 0 {
            call_once(provider, prompt).await?
        } else {
            let feedback = format!(
                "{prompt}\n\n## 重试要求\n上一轮输出解析失败：{last_err}\n\
                 请严格按输出 JSON 契约重新输出，只输出一个 JSON 对象。"
            );
            call_once(provider, &feedback).await?
        };
        let Some(json_text) = extract_json_object(&text) else {
            last_err = "输出中未找到 JSON 对象".to_string();
            continue;
        };
        match serde_json::from_str::<serde_json::Value>(json_text) {
            Ok(value) => match parse_audit_json(&value) {
                Ok(dims) => {
                    let summary = value
                        .get("summary")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    return Ok((dims, summary));
                }
                Err(e) => last_err = e.to_string(),
            },
            Err(e) => last_err = format!("JSON 语法错误: {e}"),
        }
    }
    Err(anyhow::anyhow!("审计输出两次解析失败：{last_err}"))
}
