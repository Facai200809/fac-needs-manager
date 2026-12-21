# 步骤 03：问卷 DTO（shared/schema/api.rs）

> 文件：`src/shared/schema/api.rs`（追加）
> 依赖：[步骤 01](./01-shared-models-migration.md)（实体字段对齐）

---

## 目标

定义问卷查询与提交的对外 DTO（camelCase），前端协议与 gateway 实现以此为准。

---

## 模块结构

```
src/shared/schema/api.rs   [修改] 追加问卷 DTO 段
```

---

## 核心定义

```rust
// ── 问卷查询出参 ──

pub struct QuestionnaireItemOut {
    pub id: i64,
    pub question_key: String,
    pub sort_order: i32,
    pub question: String,
    pub options: Option<Value>,      // 字符串数组
    pub multi_select: bool,
    pub answer: Option<String>,
    pub answer_text: Option<String>,
    pub status: String,              // unanswered / answered / skipped
    pub created_at: i64,
    pub answered_at: Option<i64>,
}

pub struct QuestionnaireRoundOut {
    pub id: i64,
    pub run_id: i64,
    pub batch: i32,
    pub turn: Option<i32>,
    pub summary: Option<String>,
    pub status: String,              // collecting / submitted / superseded / invalidated
    /// { answered: i64, total: i64 }（answered 口径 = status ∈ {answered, skipped}）
    pub progress: QuestionnaireProgressOut,
    pub items: Vec<QuestionnaireItemOut>,   // sort_order 升序
    pub created_at: i64,
    pub submitted_at: Option<i64>,
}

pub struct QuestionnaireProgressOut { pub answered: i64, pub total: i64 }

// ── 提交答卷 ──

pub struct SubmitAnswerItem {
    pub question_key: String,
    /// skip=true 时可空
    pub answer: String,
    /// 显式跳过（Q4 决议）；缺省 false
    #[serde(default)]
    pub skip: bool,
}

pub struct SubmitAnswersIn {
    pub answers: Vec<SubmitAnswerItem>,
    /// 答卷附言（落 items.answer_text）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// 会话级 LLM 指定（透传 Resume payload，语义同 ChatIn）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

pub struct SubmitAck {
    pub round_id: i64,
    pub job_id: i64,
    pub job_kind: String,            // 恒 "resume"
}
```

---

## 调用关系

```
gateway/api/questionnaire.rs（步骤 05/06）──组装/消费──▶ 本 DTO
frontend/src/types.ts（步骤 09）──镜像定义──▶ 本 DTO（camelCase）
```

---

## 设计要点

1. **实体不直接出 API**（coding-rule §4）：实体在 shared/models，DTO 在 shared/schema，gateway 负责转换。
2. **progress 由 gateway 计算**而非落库：避免进度列与 items 状态双真源。
3. **skip 表达在提交侧**（Q4 决议）：入参用 `skip: bool` 而非约定魔串，校验规则显式——skip=true 允许 answer 为空，落库 status=skipped。
4. **provider/model 透传**：与 ChatIn 同语义（会话级 LLM 指定），答卷拉起的 Resume 沿用同一选择。
