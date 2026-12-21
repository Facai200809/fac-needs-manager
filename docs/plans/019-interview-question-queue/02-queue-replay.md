# 步骤 02：SSE 回放段改队列快照

> 文件：`src/shared/interview_domain.rs`、`src/gateway/sse.rs`
> 依赖：[步骤 01](./01-queue-semantics.md)

---

## 目标

回放段由"最新一张卡"改为"当前队列"：最近一次 run 发出的全部 ask/wrap_up 卡。

---

## 核心定义

```rust
// shared/schema/api.rs：QuestionCardDto 增加 answered 字段（ADR-018 决策 5 补充）
pub struct QuestionCardDto {
    pub message_id: i64,
    pub status: String,           // 卡片原始状态 "ask" | "listen" | "wrap_up"
    /// 读侧推导：不在最新非空队列快照中 = 已回答（前端渲染"已回答"卡片）
    /// wrap_up 卡恒 false；实时段新推的卡天然 false
    pub answered: bool,
    pub main: String,
    pub follow_ups: Vec<String>,
    pub created_at: i64,
}

// shared/interview_domain.rs：新查询助手（SSE 回放段与 GET 共用的分组逻辑）
/// 提取当前队列：最近一次 run 发出的全部题卡
/// - 输入：该项目 role=tool 消息倒序流（复用既有查询路径）
/// - 分组依据：优先按 chat_messages.batch 分组（以表实际字段为准）；
///   无 batch 列退化用 created_at 间隔聚类（间隔 > QUEUE_RUN_GAP_SECS=90 视为跨 run）
/// - 跳过无 ask/wrap_up 卡的 run（纯消化 run）：避免空快照把全量历史误标已回答
/// - 返回：最近非空一组中的全部题卡（含 wrap_up 卡）
pub fn latest_queue_cards(msgs: Vec<ChatMessageModel>) -> Vec<QuestionCard>;

/// answered 推导：不在最新非空快照中的题卡 → true
/// - GET /interview/questions 每次请求计算一次 latest_queue_cards，再对全量卡打标
pub fn mark_answered(all: Vec<QuestionCardDto>, queue: &[QuestionCard]) -> Vec<QuestionCardDto>;

// gateway/sse.rs question_card_stream 回放段：
// 旧：parse 命中的第一条（当前卡）
// 新：latest_queue_cards(...) 全量发出（每张一个 SSE 事件，answered=false，事件结构不变）
// 实时段、NOTIFY、重连回调逻辑不变（重连回调同样改调 latest_queue_cards）

// gateway/api/interview.rs list_question_cards：
// 查全量卡（倒序分页，含已答卡）→ latest_queue_cards 一次 → mark_answered 打标 → DTO
```

---

## 调用关系

```
PAD ──GET /stream/questions──► question_card_stream
  ├─ 回放段：latest_queue_cards ──► N 张卡 DTO 依序发出（answered=false）
  └─ 实时段（不变）：NOTIFY → 查消息 → parse → 单卡 DTO（answered=false）
PAD ──GET /interview/questions──► 全量卡 + mark_answered ──► 倒序分页 DTO（含"已回答"卡）
Web 需求详情 ──GET /api/projects/{id}/requirements──► sources[].fragment{seq,start,end}
  └─ 组装处批量查片段行（避免 N+1：单条目 sources ≤ 数条，逐条查可接受）
```

---

## 设计要点

1. **当前队列的判定优先用 batch 字段**：chat_messages 若已按 batch 标注 run 归属，分组零启发式；仅当无 batch 列时退化用时间间隔聚类（常量 QUEUE_RUN_GAP_SECS = 90，短 run 2~4 turn 远小于该间隔）
2. **跳过无卡 run**：纯消化 run（agent 只落条目不出题）不产生快照——取"最近非空快照"而非"最近快照"，否则空快照会把全量历史误标已回答
3. **answered 是纯读侧推导**（ADR-018 决策 5 补充）：零写路径、零新状态字段——闭合信息仍然只活在快照里，物化为字段是 DTO 组装时的一次集合差运算
4. **GET 历史端点只加打标逻辑**：倒序分页语义不变，每张卡多一个 answered 字段——前端渲染"已回答"卡的数据源
5. **不新增事件类型**：SSE 事件结构（单卡 DTO）不变，只是回放段条数从 1 变 N、DTO 多一个字段——PAD 端无需新事件解析
