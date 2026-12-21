# 步骤 02：领域层与 DTO 改造

> 文件：`src/shared/interview_domain.rs`、`src/shared/schema/api.rs`
> 依赖：[步骤 01](./01-card-table-migration.md)（interview_question_card 实体）

---

## 目标

QuestionCard JSON 增 `id` 字段（表行 id 回写进 tool_result JSON，闭合工具与 NOTIFY 的引用锚点）；QuestionCardDto 增 `cardId`/`answerSummary`；DTO 组装点改从表行出发；退役读侧推导函数。

---

## 核心定义

```rust
// shared/interview_domain.rs

pub struct QuestionCard {
    pub kind: String,
    /// 表行 id（interview_question 出卡时回写；0 = 旧数据回填前的消息卡）
    #[serde(default)]
    pub id: i64,
    pub status: QuestionCardStatus,   // Ask | Listen | WrapUp（JSON 三态不变，answered 只在表）
    pub main: String,
    pub follow_ups: Vec<String>,
    pub created_at: i64,
}

// 表行 → DTO 组装（SSE 回放/实时/重连与 GET 历史共用，替代原 card_to_dto(message_id, card)）
pub fn card_row_to_dto(row: &InterviewQuestionCard) -> QuestionCardDto { /* ... */ }

// 退役（删除）：latest_queue_cards、mark_answered
// 保留：parse_card_text / parse_question_card（loop_engine NOTIFY 点、迁移回填、校准兜底仍用）
// 保留：render_fragment_turn / calibrate_speakers 等不变
```

```rust
// shared/schema/api.rs
pub struct QuestionCardDto {
    /// 兼容保留：发出卡的消息 id（回填前的历史锚点；表行为空时 = 0）
    pub message_id: i64,
    /// 卡表行 id（闭合工具引用锚点，前端 key 建议换用此字段）
    pub card_id: i64,
    /// ask | listen | wrap_up | answered（表内真实状态）
    pub status: String,
    /// status == "answered"（真实状态，不再是读侧推导）
    pub answered: bool,
    pub main: String,
    pub follow_ups: Vec<String>,
    /// 答案摘要（interview_answer 闭合时写入；未闭合 null）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer_summary: Option<String>,
    pub created_at: i64,
}
```

---

## 调用关系

```
gateway SSE / GET ──> card_row_to_dto(row) ──> QuestionCardDto（含 answered/answer_summary）
loop_engine persist ──> parse_question_card(msg.content) ──> card.id（回填 message_id + NOTIFY 引用）
迁移回填 ──> parse_question_card ──> 卡行（status 原样，无 id 语义参与）
```

---

## 设计要点

1. **answered 语义迁移**：JSON 三态不变、answered 只存在于表——消息 JSON 不可变性不破，闭合是纯表操作；DTO 的 `answered = status == "answered"` 是真实状态读取，非推导。
2. **message_id 兼容保留**：安卓端既有 `after` 游标与前端 key 依赖 message_id，字段保留（可空行返回 0），`cardId` 作为新锚点渐进替换。
3. **退役而非兼容**：latest_queue_cards/mark_answered 直接删除（文档红线：不留墓碑），相关测试在步骤 06 一并删除。
