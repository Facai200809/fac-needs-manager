# 步骤 4：gateway DTO 扩展 + 提交侧下标直映射

> 文件：`src/shared/schema/api.rs`、`src/gateway/api/questionnaire.rs`
> 依赖：[步骤 1](./01-display-columns.md)（display 列）

---

## 目标

出参 DTO 透出 display 三字段；提交答卷时把人话答案按下标直映射回原版选项文本落 answer 列（选择题零 LLM 零失真），自由文本原话透传，display_answer 存用户原文。

---

## 模块结构

```
src/shared/schema/api.rs               ← QuestionnaireItemOut 加 3 字段
src/gateway/api/questionnaire.rs       ← 映射助手 + submit 写列 + to_item_out 透出
```

---

## 核心定义

```rust
// schema/api.rs（camelCase 自动生效）：
pub struct QuestionnaireItemOut {
    // ...既有字段不动...
    /// 人话版题面（None=未翻译，前端 fallback question）
    pub display_question: Option<String>,
    /// 人话版选项（前缀下标对齐 options）
    pub display_options: Option<Value>,
    /// 用户实际提交的答案文本（回显用；None=未答/旧轮）
    pub display_answer: Option<String>,
}

// gateway/api/questionnaire.rs 新增纯函数助手：
/// 提交答案 → (落库 answer, 回显 display_answer)。
/// 规则（ADR-016 决策 3）：答案片段在 display_options 中命中下标 i 且 i 落在
/// 原版 options 范围内 → 落原版 options[i]；命中逃生选项（i 超出原版范围）或
/// 未命中（自由输入）→ 原样透传；item 无 display_options（旧轮/回退轮）→ 原样透传。
/// 多选答案按「、」拆分逐片段映射后重组（与前端提交拼接格式一致）。
fn map_answer_to_original(item: &ItemModel, submitted: &str) -> (String, String);

// submit_answers 内 items 写列处追加：
//   let (answer, display) = map_answer_to_original(item, &a.answer);
//   answer: Set(Some(answer)), display_answer: Set(Some(display))
// to_item_out / assemble_round：透出三新字段（display_answer 读实体列）
```

---

## 调用关系

```
前端提交（answer = 人话文本，SubmitAnswersIn 契约不变）
  → submit_answers 校验链（不变）
  → 逐题 map_answer_to_original
      ├ display_options 前缀命中 → 原版 options[i]（专业答案）
      ├ 逃生选项 / 自由输入 / 无 display_options → 原样透传
  → ItemActive { answer, display_answer, ... }   // 同事务，原校验链不动
  → build_decisions / round_answers_content / summarize_answered
      消费 answer（专业版）→ Agent 拿到专业答案配专业题面   // 三处零改动
```

---

## 设计要点

1. 直映射放在提交单一收口点：answer 列语义保持"与原版题面配对的专业答案"，下游三处注入（Resume decisions / 延续 run 投影 / 上下文摘要）零改动——ADR-016 决策 3 的核心收益
2. 多选拆分用「、」与前端 AskUserCard 拼接格式对齐（现状已如此回显）；拆分后逐片段独立判定命中，自由输入片段与选项片段可混合
3. 命中判定用精确等值匹配 display_options：前端点选的选项文本必然原样提交；不引入模糊匹配（歧义交给自由输入透传路径）
4. 逃生选项命中（下标超出原版范围）按原话透传，「你帮我定」文本进对话后主 Agent 自行消化为提案——无需任何特殊协议
5. SubmitAnswersIn 入参契约不变：前端仍提交它看到的文本，映射是服务端纯内部行为，api-contract 仅需补出参字段
