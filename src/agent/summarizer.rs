//! 纪要总结执行体（ADR-017）：会议转写片段 → 纪要小节 markdown。
//!
//! 独立上下文由函数签名保证：不接会话历史、不接 DB，输入只有既有纪要尾部 +
//! 新片段——纪要连续性靠"上一段纪要尾部"传递，而非全量重总结（成本与上下文
//! 长度双重抑制，长会议不爆炸）。与 translator / auditor 同构的独立性结构保证；
//! 归 agent 层（worker→agent 合法），gateway 永不触本模块。
//!
//! 失败语义与 translator 相同：总结失败要隐形（调用方回退原文片段），绝不让
//! 纪要层挂死流程——纪要是增强不是闸门。纯文本输出（非 JSON 契约），复制
//! translator 的重试骨架而非强行抽公共 trait（抽骨架收益 < 引入耦合成本）。

use std::sync::Arc;

use futures::StreamExt;

use crate::agent::provider::{LlmProvider, LlmResolver, StreamEvent};
use crate::shared::schema::chat::{ConversationHistory, Message};

/// 纪要输出截断上限（字符）：单片段纪要小节上限，超限截断（常量化便于调参）
pub const MINUTES_SECTION_MAX_CHARS: usize = 2000;

/// 纪要总结输入
pub struct SummarizeInput<'a> {
    /// 既有纪要尾部（供上下文延续；首片段 None）
    pub prev_minutes_tail: Option<&'a str>,
    /// 片段序号（纪要小节标题用）
    pub fragment_seq: i32,
    /// ASR 转写片段原文
    pub fragment_text: &'a str,
}

/// 总结入口。返回 Err = 调用环境故障（LLM 解析器故障，调用方 fail job）；
/// 返回 Ok(None) = 总结失败（重试耗尽 / summarizer-model 解析失败），调用方
/// 回退原文。Ok(Some(text)) = 纪要小节文本（已校验非空、已截断到上限）。
pub async fn summarize_fragment(
    llm: &LlmResolver,
    summarizer_model: Option<&str>,
    input: SummarizeInput<'_>,
) -> anyhow::Result<Option<String>> {
    // 解析失败（模型未登记/停用）按 None 回退——纪要层故障不 fail 流程
    // （语义同 translator：配置项可选，不做启动期强校验）
    let provider = match llm.resolve(None, summarizer_model).await {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(error = %e, "纪要总结模型解析失败，回退原文片段");
            return Ok(None);
        }
    };
    let prompt = build_prompt(&input);
    Ok(summarize_with_retry(&provider, &prompt).await)
}

/// 组装总结输入：纪要撰写规范 + 既有纪要尾部 + 转写片段 + 输出契约。
///
/// 禁止：注入任何对话历史 / chat_messages / 问卷轮次内容。
fn build_prompt(input: &SummarizeInput<'_>) -> String {
    let mut p = String::from(
        "你是会议纪要撰写者。把下方的会议转写片段整理为该片段的纪要小节。\
         你与对话过程完全隔离，只能依据下方给到的既有纪要尾部与转写片段，\
         不得假设存在其他上下文。\n\n\
         ## 撰写规范\n\
         - 只依据转写片段的显式内容归纳，不得臆造会议中未提及的信息。\n\
         - 提炼为要点式短句，不写论文腔；保留关键数字、名词与人名。\n\
         - 转写片段中的口语重复、语气词一律去除。\n\n\
         ## 输出契约（只输出该片段的纪要小节 markdown，不要输出任何其他文字）\n\
         ### 片段 N（N 用给定片段序号）\n\
         - 会议要点：…\n\
         - 关键决策/结论：…\n\
         - 待澄清问题：…（无可写\"无\"）\n\n",
    );
    match input.prev_minutes_tail {
        Some(tail) => {
            p.push_str("## 既有纪要尾部（上下文延续参考，禁止复述）\n");
            p.push_str(tail.trim());
            p.push_str("\n\n");
        }
        None => p.push_str("## 既有纪要尾部\n（无，本片段是会议首段）\n\n"),
    }
    p.push_str(&format!(
        "## 待总结转写片段（片段序号 {}）\n",
        input.fragment_seq
    ));
    p.push_str(input.fragment_text.trim());
    p
}

/// 单次独立调用：累积 TextDelta 直到 End（忽略 ReasoningDelta），返回全文。
/// 流中 Failed 事件 → Err（重试语义由 summarize_with_retry 统一处理）。
async fn call_once(provider: &Arc<dyn LlmProvider>, prompt: &str) -> anyhow::Result<String> {
    let mut history = ConversationHistory::new();
    history.push(Message::system(
        "你是会议纪要撰写者，只输出一个纪要小节 markdown（按给定输出契约的固定结构），\
         不输出任何其他文字。",
    ));
    history.push(Message::user(prompt.to_string()));

    let mut stream = provider.chat_stream(&history, &[]).await?;
    let mut text = String::new();
    while let Some(ev) = stream.next().await {
        match ev {
            StreamEvent::TextDelta(t) => text.push_str(&t),
            StreamEvent::ReasoningDelta(_) => {}
            StreamEvent::End { .. } => break,
            StreamEvent::Failed(e) => anyhow::bail!("纪要总结 LLM 流失败: {e}"),
            StreamEvent::ToolUse(_) => anyhow::bail!("纪要总结调用不应产生工具调用"),
        }
    }
    Ok(text)
}

/// 纯文本校验：非空；超上限截断（常量化便于调参）。
fn validate(text: &str) -> anyhow::Result<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        anyhow::bail!("纪要输出为空");
    }
    Ok(trimmed.chars().take(MINUTES_SECTION_MAX_CHARS).collect())
}

/// 重试骨架（同 translator）：2 次，把校验错误附回重问；耗尽 → Ok(None)。
/// LLM 流故障同样计入重试；耗尽后 Ok(None)（总结失败隐形回退，不 Err）。
async fn summarize_with_retry(provider: &Arc<dyn LlmProvider>, prompt: &str) -> Option<String> {
    let mut last_err = String::new();
    for attempt in 0..2 {
        let text = if attempt == 0 {
            match call_once(provider, prompt).await {
                Ok(t) => t,
                Err(e) => {
                    last_err = e.to_string();
                    continue;
                }
            }
        } else {
            let feedback = format!(
                "{prompt}\n\n## 重试要求\n上一轮输出校验失败：{last_err}\n\
                 请严格按输出契约重新输出纪要小节，不要输出任何其他文字。"
            );
            match call_once(provider, &feedback).await {
                Ok(t) => t,
                Err(e) => {
                    last_err = e.to_string();
                    continue;
                }
            }
        };
        match validate(&text) {
            Ok(out) => return Some(out),
            Err(e) => last_err = e.to_string(),
        }
    }
    tracing::warn!(error = %last_err, "纪要总结两次未通过校验，回退原文片段");
    None
}
