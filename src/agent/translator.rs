//! 翻译者（ADR-016）：ask_user 出卷边界的题面人话化执行体。
//!
//! 独立上下文由函数签名保证：不接会话历史，只接题面 + 上下文摘要——
//! 与 auditor.rs 同构的独立性结构保证。归 agent 层：调用方是 runner
//! （worker→agent 合法）；gateway 永不触本模块。
//!
//! 失败语义与审计者相反：审计失败要可见（gate 拦定稿），翻译失败要隐形
//! （回退原版继续出卷）——降门槛是增强层，宁可不降不能挂死。校验器只保形
//! 不保义：保形（题数/下标对齐）交给纯代码，校验不过即整体回退，禁止部分
//! 成功造成题面错位。

use std::sync::Arc;

use futures::StreamExt;
use serde_json::Value;

use crate::agent::provider::{LlmProvider, LlmResolver, StreamEvent};
use crate::shared::schema::chat::{ConversationHistory, Message};

/// 单题翻译结果（与输入题面按下标一一对应，key 原样回传）
#[derive(Debug, Clone)]
pub struct TranslatedQuestion {
    pub key: String,
    pub display_text: String,
    /// 与原版 options 前缀下标对齐；末尾可附加一项「你帮我定」逃生选项
    /// （仅原题有选项时允许附加；无选项题为 None 表示仅翻译题面）
    pub display_options: Option<Vec<String>>,
}

/// 翻译输入题面（与 worker::questionnaire::QuestionDraft 同构，避免 worker→agent
/// 反向依赖：translator 定义自己的输入类型，runner 侧转换）
pub struct SourceQuestion {
    pub key: String,
    pub text: String,
    pub options: Option<Vec<String>>,
}

/// 翻译入口。返回 None = 翻译层整体失败（重试耗尽/LLM 故障），调用方回退原版；
/// 返回 Some = 全部题已通过结构校验。禁止半数成功半数回退（一致性）。
/// Err 仅保留给调用环境故障（LLM 解析器故障）；translator_model 解析失败
/// 按 None 回退（配置项可选，不做启动期强校验）。
pub async fn translate_questions(
    llm: &LlmResolver,
    translator_model: Option<&str>,
    context_digest: &str,
    questions: &[SourceQuestion],
) -> anyhow::Result<Option<Vec<TranslatedQuestion>>> {
    if questions.is_empty() {
        return Ok(Some(Vec::new()));
    }
    // 解析失败（模型未登记/停用）按 None 回退——翻译层故障不 fail run
    let provider = match llm.resolve(None, translator_model).await {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(error = %e, "翻译者模型解析失败，回退原版题面");
            return Ok(None);
        }
    };
    let prompt = build_translate_prompt(questions, context_digest);
    Ok(translate_with_retry(&provider, &prompt, questions).await)
}

/// 组装翻译者输入：人话化规范 + 上下文摘要 + 题面清单 + 输出 JSON 契约。
///
/// 禁止：注入任何对话历史 / chat_messages / 问卷轮次内容。
fn build_translate_prompt(questions: &[SourceQuestion], context_digest: &str) -> String {
    let mut p = String::from(
        "你是问卷题面人话化翻译者。把下方的专业题面逐题改写成普通客户一听就懂的\
         大白话，原意不变。你与对话过程完全隔离，只能依据下面给到的题面与场景摘要，\
         不得假设存在其他上下文。\n\n\
         ## 翻译规范\n\
         - 决策确认型句式：「X 需要吗 / 够不够 / 行不行」，不写论文腔。\n\
         - 禁止裸用术语（内网/私有化/迁移/持久化等）：必须用时跟一句生活化括号\
         注解，如「私有化部署（装在客户自己的服务器上）」。\n\
         - 场景化提问：结合场景摘要说人话，不改变题目要问的信息点。\n\
         - 有选项的题可在选项末尾追加一项「你帮我定」（让用户把选择权交还），\
         也可以不加；原有选项的顺序与数量禁止改动，选项文本同样要人话化。\n\
         - 不增删题、不合并题、不改题目顺序。\n\n\
         ## 输出 JSON 契约（只输出一个 JSON 对象，不要输出任何其他文字）\n\
         {\"translations\": [{\"key\": \"题 key 原样回传\", \"display_text\": \"人话版题面\", \
         \"display_options\": [\"人话版选项\", ...] 或 null}]}\n\
         translations 数组必须与输入题面等长且顺序一致；原题无选项时 display_options \
         必须为 null。\n\n",
    );
    p.push_str("## 场景摘要（本轮出卷的对话语境）\n");
    p.push_str(context_digest.trim());
    p.push_str("\n\n## 待翻译题面\n");
    for q in questions {
        p.push_str(&format!("- key={}：{}\n", q.key, q.text));
        match &q.options {
            Some(opts) => p.push_str(&format!("  选项：{}\n", opts.join(" / "))),
            None => p.push_str("  选项：无\n"),
        }
    }
    p
}

/// 单次独立调用：累积 TextDelta 直到 End（忽略 ReasoningDelta），返回全文。
/// 流中 Failed 事件 → Err（调用层故障；重试语义由 translate_with_retry 统一处理）。
async fn call_once(provider: &Arc<dyn LlmProvider>, prompt: &str) -> anyhow::Result<String> {
    let mut history = ConversationHistory::new();
    history.push(Message::system(
        "你是问卷题面人话化翻译者，只输出一个符合契约的 JSON 对象，不输出任何其他文字。\
         题数、顺序、key 一律与输入一致，禁止增删改题。",
    ));
    history.push(Message::user(prompt.to_string()));

    let mut stream = provider.chat_stream(&history, &[]).await?;
    let mut text = String::new();
    while let Some(ev) = stream.next().await {
        match ev {
            StreamEvent::TextDelta(t) => text.push_str(&t),
            StreamEvent::ReasoningDelta(_) => {}
            StreamEvent::End { .. } => break,
            StreamEvent::Failed(e) => anyhow::bail!("翻译 LLM 流失败: {e}"),
            StreamEvent::ToolUse(_) => anyhow::bail!("翻译调用不应产生工具调用"),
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

/// 纯代码结构校验（保形不保义）：题数/key 顺序一致；display_text 非空；
/// display_options 长度 == 原版长度 或 == 原版长度+1（逃生选项仅限有选项题）；
/// 选项逐项非空；原题无选项时不允许附选项。
fn validate(
    value: &Value,
    questions: &[SourceQuestion],
) -> anyhow::Result<Vec<TranslatedQuestion>> {
    let arr = value
        .get("translations")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow::anyhow!("缺少 translations 数组"))?;
    if arr.len() != questions.len() {
        anyhow::bail!(
            "题数不符：输入 {} 题，输出 {} 题",
            questions.len(),
            arr.len()
        );
    }
    let mut out = Vec::with_capacity(questions.len());
    for (idx, (q, item)) in questions.iter().zip(arr.iter()).enumerate() {
        let key = item
            .get("key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("第 {} 题缺 key", idx))?;
        if key != q.key {
            anyhow::bail!("第 {} 题 key 不匹配：期望 {}，得到 {}", idx, q.key, key);
        }
        let display_text = item
            .get("display_text")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("第 {} 题 display_text 为空", idx))?;
        // JSON null 视同缺省（模型按契约对无选项题输出 null）
        let disp_raw = item.get("display_options").filter(|v| !v.is_null());
        let display_options = match (&q.options, disp_raw) {
            // 原题无选项：不允许附选项
            (None, Some(_)) => {
                anyhow::bail!("第 {} 题原题无选项，不允许输出 display_options", idx)
            }
            (None, None) => None,
            (Some(orig), raw) => {
                let arr = raw
                    .and_then(|v| v.as_array())
                    .ok_or_else(|| anyhow::anyhow!("第 {} 题 display_options 非数组", idx))?;
                if arr.len() != orig.len() && arr.len() != orig.len() + 1 {
                    anyhow::bail!(
                        "第 {} 题选项数不符：原版 {} 项，输出 {} 项（允许 +1 逃生选项）",
                        idx,
                        orig.len(),
                        arr.len()
                    );
                }
                let opts: Vec<String> = arr
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        v.as_str()
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| anyhow::anyhow!("第 {} 题第 {} 个选项为空", idx, i))
                    })
                    .collect::<anyhow::Result<_>>()?;
                Some(opts)
            }
        };
        out.push(TranslatedQuestion {
            key: key.to_string(),
            display_text,
            display_options,
        });
    }
    Ok(out)
}

/// 重试骨架（仿 auditor）：2 次，把校验错误附回重问；耗尽 → Ok(None)。
/// LLM 流故障同样计入重试；耗尽后 Ok(None)（翻译失败隐形回退，不 Err）。
async fn translate_with_retry(
    provider: &Arc<dyn LlmProvider>,
    prompt: &str,
    questions: &[SourceQuestion],
) -> Option<Vec<TranslatedQuestion>> {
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
                 请严格按输出 JSON 契约重新输出，只输出一个 JSON 对象。"
            );
            match call_once(provider, &feedback).await {
                Ok(t) => t,
                Err(e) => {
                    last_err = e.to_string();
                    continue;
                }
            }
        };
        let Some(json_text) = extract_json_object(&text) else {
            last_err = "输出中未找到 JSON 对象".to_string();
            continue;
        };
        match serde_json::from_str::<Value>(json_text) {
            Ok(value) => match validate(&value, questions) {
                Ok(out) => return Some(out),
                Err(e) => last_err = e.to_string(),
            },
            Err(e) => last_err = format!("JSON 语法错误: {e}"),
        }
    }
    tracing::warn!(error = %last_err, "翻译两次校验未通过，回退原版题面");
    None
}
