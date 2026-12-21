# 步骤 4：纪要总结执行体（agent 层）

> 文件：`src/agent/summarizer.rs`（新）
> 依赖：[步骤 1](./01-foundation.md)（llm.summarizer-model 配置）；可与步骤 02 / 03 并行

---

## 目标

独立的会议纪要总结执行体：输入（既有纪要尾部 + 新转写片段），输出（该片段的纪要小节 markdown）。对齐 translator.rs / auditor.rs 的"独立上下文由函数签名保证"模式；失败语义与 translator 相同——总结失败要隐形（回退原文片段），绝不让纪要层挂死流程（ADR-017：纪要是增强不是闸门）。

---

## 模块结构

```
agent/summarizer.rs   ← 纯 LLM 执行体，无 DB / 无文件 IO；调用方是 worker runner（worker→agent 合法）
```

---

## 核心定义

```rust
// ── agent/summarizer.rs（新）──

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
/// 返回 Ok(None) = 总结失败（重试耗尽 / summarizer-model 解析失败），调用方回退原文。
/// Ok(Some(text)) = 纪要小节文本（已校验非空、已截断到上限）。
pub async fn summarize_fragment(
    llm: &LlmResolver,
    summarizer_model: Option<&str>,
    input: SummarizeInput<'_>,
) -> anyhow::Result<Option<String>> { /* ... */ }

// 内部骨架与 translator.rs 同构：
// build_prompt(input)   —— 纪要撰写规范 + 既有纪要尾部 + 转写片段 + 输出契约
// call_once(provider)   —— 单次独立调用，累积 TextDelta 到 End（忽略 ReasoningDelta）
// validate(text)        —— 非空、长度上限截断（纯文本输出，无需 JSON 提取）
// summarize_with_retry  —— 2 次重试，耗尽 → Ok(None)
```

输出契约（prompt 内声明）：只输出该片段的纪要小节 markdown，结构固定为

```
### 片段 N
- 会议要点：…
- 关键决策/结论：…
- 待澄清问题：…（无可写"无"）
```

---

## 调用关系

```
worker runner（步骤 05，Summarize 分支）
  └► agent::summarizer::summarize_fragment
       └► llm.resolve(None, summarizer_model)   // 缺省回退默认模型
       └► provider.chat_stream（独立 ConversationHistory，不带任何对话历史）
```

---

## 设计要点

1. **归 agent 层**：与 translator / auditor 同构——依赖矩阵 worker→agent 合法，gateway 永不触 LLM 执行体（项目铁律）。
2. **独立上下文由签名保证**：不接会话历史、不接 DB，输入只有既有纪要尾部 + 新片段——纪要连续性靠"上一段纪要尾部"传递，而非全量重总结（成本与上下文长度双重抑制，长会议不爆炸）。
3. **失败语义照抄 translator**：Ok(None) 隐形回退；Err 只留给调用环境故障。总结失败的回退动作（原文直通管线）在步骤 05 实现，本模块不管。
4. **复用决策记录**：translator.rs 的重试骨架 / call_once / 校验模式是最近似实现，但其函数为私有且语义绑定"题面翻译"（JSON 契约）；本模块为纯文本输出，复制骨架而非强行抽公共 trait（抽骨架的收益 < 引入耦合的成本，用户偏好反对过度抽象）。
