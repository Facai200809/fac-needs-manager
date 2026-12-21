//! 访谈领域服务（ADR-018）：题卡结构与解析、片段渲染、说话人角色校准
//!
//! 纯函数化归 shared（coding-rule：IO 编排留在 worker/gateway）：题卡解析被
//! gateway SSE/GET、worker 校准与迁移回填共用；题卡状态权威是
//! interview_question_cards 表（ADR-018 闭合机制修订——闭合由 interview_answer
//! 显式写表，answered 是真实状态而非读侧推导）；片段渲染模板前缀
//! 「【访谈片段 seq=」是历史折叠（步骤 07）的识别锚点，改模板必须同步折叠识别逻辑。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::shared::models::interview_question_card::Model as CardModel;
use crate::shared::models::interview_question_card::CardStatus;
use crate::shared::models::meeting_fragment::Model as FragmentModel;
use crate::shared::schema::api::QuestionCardDto;

/// 题卡类型标记（tool_result content JSON 的识别键）
pub const QUESTION_CARD_KIND: &str = "question_card";

/// 管线模式（projects.mode 值域，ADR-018）
pub const MODE_QUESTIONNAIRE: &str = "questionnaire";
pub const MODE_INTERVIEW: &str = "interview";

/// 片段 turn 渲染模板前缀（历史折叠的识别锚点，改渲染模板必须同步折叠识别）
pub const FRAGMENT_TURN_PREFIX: &str = "【访谈片段 seq=";

/// 题卡状态：ask=照读主问题；listen=暂无新问题；wrap_up=收敛结束卡（ADR-018 决策 7）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QuestionCardStatus {
    Ask,
    Listen,
    WrapUp,
}

impl QuestionCardStatus {
    /// 存储串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Listen => "listen",
            Self::WrapUp => "wrap_up",
        }
    }
}

/// 题卡结构（interview_question 工具 tool_result content 的 JSON 形态）：
/// 题卡持久化 = tool_result content（不建新表、不加 ContentBlock 变体，
/// ADR-018 决策 5——问答闭环靠 checkpoint 历史，零新增写入路径）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuestionCard {
    /// 类型标记恒为 "question_card"——gateway 解析 role=tool 消息的识别键
    pub kind: String,
    /// 题卡表行 id（interview_question 出卡时回写，闭合工具/NOTIFY 引用锚点；
    /// 0 = 旧数据回填期消息卡，serde default 兼容无 id 的历史 JSON）
    #[serde(default)]
    pub id: i64,
    pub status: QuestionCardStatus,
    /// 照读主问题（listen 态为空串；wrap_up 态为收尾确认文案）
    pub main: String,
    /// 备用问法（≤2，客户已覆盖时换着读）
    pub follow_ups: Vec<String>,
    pub created_at: i64,
}

/// 表行 → DTO 组装（SSE 回放/实时/重连与 GET 历史共用）：
/// answered/answer_summary 随表行读取（真实状态，ADR-018 闭合机制修订）
pub fn card_row_to_dto(row: &CardModel) -> QuestionCardDto {
    QuestionCardDto {
        message_id: row.message_id.unwrap_or(0),
        card_id: row.id,
        status: row.status.as_str().to_string(),
        answered: row.status == CardStatus::Answered,
        main: row.main.clone(),
        follow_ups: row
            .follow_ups
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        answer_summary: row.answer_summary.clone(),
        created_at: row.created_at,
    }
}

/// 题卡 tool_result JSON（QuestionCard）持久化用表行初值投影：
/// 出卡工具写表时同步构造（message_id/answered_at 由后续回填/闭合写）
pub fn card_row_new_values(card: &QuestionCard) -> (CardStatus, String, Value, i64) {
    let status = match card.status {
        QuestionCardStatus::Ask => CardStatus::Ask,
        QuestionCardStatus::Listen => CardStatus::Listen,
        QuestionCardStatus::WrapUp => CardStatus::WrapUp,
    };
    let follow_ups = serde_json::to_value(&card.follow_ups).unwrap_or_default();
    (status, card.main.clone(), follow_ups, card.created_at)
}

/// 从单段 tool_result content 文本解析题卡（kind 标记命中才算，其余 tool 文本忽略）
pub fn parse_card_text(content: &str) -> Option<QuestionCard> {
    let card: QuestionCard = serde_json::from_str(content).ok()?;
    if card.kind != QUESTION_CARD_KIND {
        return None;
    }
    Some(card)
}

/// 从 role=tool 消息 content（ContentBlock 数组 JSON）解析题卡：
/// 扫描 ToolResult 块，content 字符串按题卡 JSON 解析，命中即返回（gateway SSE/GET 共用）
pub fn parse_question_card(content: &Value) -> Option<QuestionCard> {
    content.as_array()?.iter().find_map(|b| {
        let text = b.get("content")?.as_str()?;
        parse_card_text(text)
    })
}

/// ASR 说话人角色映射（projects.speaker_map 的 JSON 形态；None=未校准）
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerMap {
    /// 客户经理（FDE）侧说话人标签
    pub fde: Vec<String>,
    /// 客户侧说话人标签
    pub customers: Vec<String>,
}

/// 校准候选分段（片段 segments JSON 的最小投影）
#[derive(Clone, Debug)]
pub struct SegmentRef {
    pub speaker: String,
    pub text: String,
}

/// 首问模糊匹配校准阈值：ASR 对照读原文有转写误差（数字/语气词/标点差异），
/// 相似度按归一化最长公共子序列长度 / max(len) 计算，阈值放宽到 0.45
pub const CALIBRATE_THRESHOLD: f64 = 0.45;

/// 题卡原文与片段分段的模糊匹配校准（无 LLM，纯文本）：
/// 1. 对每个候选分段计算相似度（归一化后 LCS 长度 / max(len)）
/// 2. 相似度最高且过阈值的分段 speaker → fde，其余标签去重 → customers
/// 3. 无任何分段过阈值 → None（脱稿/无题卡，保持未校准，prompt 推断兜底）
pub fn calibrate_speakers(card_text: &str, candidates: &[SegmentRef]) -> Option<SpeakerMap> {
    let card = normalize(card_text);
    if card.is_empty() || candidates.is_empty() {
        return None;
    }
    let mut best: Option<(&SegmentRef, f64)> = None;
    for seg in candidates {
        let seg_norm = normalize(&seg.text);
        if seg_norm.is_empty() {
            continue;
        }
        let sim = lcs_len(&card, &seg_norm) as f64 / card.len().max(seg_norm.len()) as f64;
        if sim >= CALIBRATE_THRESHOLD && best.map(|(_, s)| sim > s).unwrap_or(true) {
            best = Some((seg, sim));
        }
    }
    let (hit, _) = best?;
    let mut customers = Vec::new();
    for seg in candidates {
        if seg.speaker != hit.speaker && !customers.contains(&seg.speaker) {
            customers.push(seg.speaker.clone());
        }
    }
    Some(SpeakerMap {
        fde: vec![hit.speaker.clone()],
        customers,
    })
}

/// 文本归一化：去除空白与标点，仅保留字母/数字/汉字（ASR 转写误差集中在标点语气词）
fn normalize(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// 最长公共子序列长度（DP，字符级）
fn lcs_len(a: &[char], b: &[char]) -> usize {
    let mut prev = vec![0usize; b.len() + 1];
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            cur[j] = if a[i - 1] == b[j - 1] {
                prev[j - 1] + 1
            } else {
                prev[j].max(cur[j - 1])
            };
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// 片段渲染为访谈用户消息文本（gateway 上报落库 + worker 校准回填共用）：
/// - 模板前缀「【访谈片段 seq=」是历史折叠的识别锚点（步骤 07），不可改
/// - `[fragment:{id}]` 标注对齐既有 `[msg:id]` 溯源惯例——模型引用片段来源
///   拿真实 id，杜绝编造 ref_id（requirement_write kind=fragment 校验依赖）
/// - 已校准 → 「客户经理(FDE)：」/「客户：」；未校准 → 原样 ASR 标签（提示词兜底）
/// - segments 缺失（questionnaire 模式误渲染等）→ 回退转写原文整体一段
pub fn render_fragment_turn(fragment: &FragmentModel, speaker_map: Option<&Value>) -> String {
    let map: Option<SpeakerMap> =
        speaker_map.and_then(|v| serde_json::from_value(v.clone()).ok());
    let body = match fragment.segments.as_ref().and_then(|v| v.as_array()) {
        Some(segments) if !segments.is_empty() => segments
            .iter()
            .filter_map(|seg| {
                let speaker = seg.get("speaker")?.as_str()?;
                let text = seg.get("text")?.as_str()?;
                let label = match &map {
                    Some(m) if m.fde.iter().any(|s| s == speaker) => "客户经理(FDE)".to_string(),
                    Some(m) if m.customers.iter().any(|s| s == speaker) => "客户".to_string(),
                    _ => speaker.to_string(),
                };
                Some(format!("{label}：{text}"))
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => fragment.content.clone(),
    };
    format!(
        "{}{}】[fragment:{}]\n{body}",
        FRAGMENT_TURN_PREFIX, fragment.seq, fragment.id
    )
}
