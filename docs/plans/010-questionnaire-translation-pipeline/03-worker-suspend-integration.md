# 步骤 3：worker 挂起路径接入翻译者

> 文件：`src/worker/runner.rs`、`src/worker/questionnaire.rs`
> 依赖：[步骤 1](./01-display-columns.md)（display 列）、[步骤 2](./02-translator-module.md)（翻译者）

---

## 目标

LoopOutcome::Suspended 分支在出卷前调用翻译者，把人话版题面随快照传入 ensure_rounds_on_suspend 一并落库；翻译失败静默回退原版，挂起时序红线不动。

---

## 模块结构

```
src/worker/
├── runner.rs          ← Suspended 分支插入翻译调用
└── questionnaire.rs   ← QuestionDraft/SuspendSnapshot 扩展 display 字段 + 落列
```

---

## 核心定义

```rust
// questionnaire.rs 扩展：
pub struct QuestionDraft {
    pub key: String,
    pub text: String,
    pub options: Option<Vec<String>>,
    pub multi_select: bool,
    /// 人话版（翻译者产物；None=回退原版，前端 fallback）
    pub display_text: Option<String>,
    /// 人话版选项（前缀下标对齐原版，末尾可含逃生选项）
    pub display_options: Option<Vec<String>>,
}
// SuspendSnapshot.questions 类型不变（Vec<QuestionDraft>）

// ensure_rounds_on_suspend 内 ItemActive 追加：
//   display_question: Set(q.display_text.clone()),
//   display_options:  Set(q.display_options.as_ref().map(|o| serde_json::to_value(o)?)),

// runner.rs Suspended 分支（出卷前、queue.complete 前）：
let source: Vec<translator::SourceQuestion> = snapshots 扁平化题面;
let translated = match translator::translate_questions(
    &deps.llm, deps.cfg.llm.translator_model.as_deref(), &text, &source,
).await {
    Ok(Some(out)) => out,           // 按快照顺序回填进各 QuestionDraft
    Ok(None) | Err(_) => vec![],    // 回退：display 字段保持 None，tracing::warn!
};
// 回填后照常 snapshot_from_call → ensure_rounds_on_suspend → complete（时序红线不动）
```

---

## 调用关系

```
LoopOutcome::Suspended
  → translator::translate_questions(llm, translator_model, run摘要, 题面集)
  → 回填 QuestionDraft.display_*（失败全量回退）
  → ensure_rounds_on_suspend（display 列随原列同事务落库）
  → queue.complete → NOTIFY agent_suspended           // 原时序不变
```

---

## 设计要点

1. 翻译插在 complete 之前：崩溃窗口语义与现有时序红线一致——complete 前崩溃 job 重试，幂等 ensure 自愈；翻译失败不影响该语义（display 为 None 照常出卷）
2. checkpoint 契约零改动：SuspendedCall.args 保持专业原版，人话版只进问卷表——agent-contract 无需变更（ADR-016 决策 1 收口边界在问卷写侧，不在 agent 协议层）
3. 快照回填按下标顺序对应（translate_questions 输出顺序 == 输入顺序），扁平化顺序 = snapshots 迭代顺序，无 key 匹配歧义
4. 摘要上下文用现成的 run 收口 text（LoopOutcome::Suspended.text）：它就是本轮对话聚合，零额外取数满足 ADR-016 决策 5 的上下文要求
5. 翻译耗时发生在挂起收尾，用户等待的是问卷出现——比插在 tool call 内（agent 层）少一次协议穿透，且 job 重试天然重放
