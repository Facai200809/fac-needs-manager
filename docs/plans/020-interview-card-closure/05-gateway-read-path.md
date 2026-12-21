# 步骤 05：gateway 读取路径改查题卡表

> 文件：`src/gateway/sse.rs`、`src/gateway/api/interview.rs`
> 依赖：[步骤 01](./01-card-table-migration.md)、[步骤 02](./02-card-domain-dto.md)（与步骤 03/04 无依赖，可并行）

---

## 目标

SSE 回放/重连/实时段与 GET 历史全部改查 `interview_question_cards` 表；answered/answer_summary 随行读取。

---

## 核心定义

```rust
// gateway/api/interview.rs

// card_to_dto(message_id, card) → 改签名（步骤 02 的 card_row_to_dto 组装点挪到此处 pub(crate)）

// load_question_queue → 改查表：
//   未闭合队列 = status=ask 全部行（按 id 升序） + 最近一张 wrap_up 行（status=wrap_up
//   按 id 降序取一）——回放段/重连快照共用；listen/answered 不在队列
//   （实现可直接返回 Vec<Model>，丢弃旧的消息元组返回形态）

// list_question_cards（GET /interview/questions）→ 改查表：
//   过滤 project_id + message_id < after（游标语义不变；null message_id 的孤儿行跳过）
//   order_by message_id desc / limit 截断
//   组 DTO（answered/answer_summary 真实状态随行）——删除 queue/marks 逻辑
```

```rust
// gateway/sse.rs question_card_stream：
//   回放段 = load_question_queue(state.db, project_id) → 逐行 card_row_to_dto
//   实时段回调：payload {cardId, messageId} → find_by_id(cardId) + project 过滤
//     → card_row_to_dto → push（不再解析消息 JSON）
//   重连回调 = 同回放段
```

---

## 调用关系

```
NOTIFY{cardId,messageId} ──> sse.rs 回调 ──> 卡行 by cardId ──> card_row_to_dto ──> SSE event
PAD 建连/重连 ──> load_question_queue（表）──> 未闭合队列全量回放
PAD 历史追溯 ──> GET /interview/questions?after&limit ──> 表分页（含 answered + answer_summary）
```

---

## 设计要点

1. **回放段带最近 wrap_up 卡**：软信号（"结束录音"引导）不能因重连丢失；后续新 ask 卡自然在队列中覆盖其视觉权重。
2. **游标语义不变**：GET 的 after 仍是 message_id（安卓端既有游标消费模式零改动）；cardId 在 DTO 中作为新锚点渐进替换。
3. **实时回调不再解析消息**：cardId 直查表，消灭"消息不存在则丢弃"的间接路径；行不存在（理论不发生）静默丢弃同现状。
