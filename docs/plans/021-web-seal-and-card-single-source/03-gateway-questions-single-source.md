# 步骤 03：gateway——题卡 GET 单真源 + SSE 信号流

> 文件：`src/gateway/api/interview.rs`、`src/gateway/sse.rs`
> 依赖：[步骤 01](./01-events-and-job-kind.md)、[步骤 02](./02-agent-notify-signal.md)

---

## 目标

GET 历史成为题卡唯一数据真源（游标改 card_id、包含 message_id 未回填孤儿卡）；题卡 SSE 流降级为信号转发（回放空、实时段只转发 NOTIFY）。

---

## 模块结构

```
src/gateway/
├── api/interview.rs   [改] list_question_cards 重写；删 load_question_queue / card_to_dto 保留
└── sse.rs             [改] question_card_stream / question_queue_events 重写
```

---

## 核心定义

```rust
// interview.rs
/// GET /api/mobile/projects/{id}/interview/questions?after=&limit=
/// 题卡表全量倒序分页（单真源，ADR-018 决策 5 单通道修订）：
/// - 不再过滤 message_id（孤儿卡 = 出卡写表成功但 run 中断未回填，是活卡必须可见）
/// - 游标 after = card_id（主键恒在），order_by_desc(id)，filter(id.lt(after))
/// - limit 缺省 20 上限 100 不变
pub async fn list_question_cards(/* 参数不变 */) -> ... {
    // 伪代码：
    // let limit = q.limit.unwrap_or(20).min(100);
    // let mut query = CardEntity::find()
    //     .filter(CardColumn::ProjectId.eq(project_id))
    //     .order_by_desc(CardColumn::Id);
    // if let Some(after) = q.after { query = query.filter(CardColumn::Id.lt(after)); }
    // rows.take(limit).map(card_to_dto)
}

// QuestionsQuery.after 语义注释更新：card_id 游标（严格小于）
// 删除 load_question_queue（SSE 队列取数点废弃，唯一调用点在 sse.rs）

// sse.rs
/// GET /api/mobile/projects/{id}/stream/questions（ADR-018 决策 5 单通道修订）：
/// 回放段为空；实时段监听 EV_QUESTION_CARDS_CHANGED，原样转发空 payload 信号事件，
/// 不重查题卡表。客户端收到信号或重连成功后重拉 GET 重建视图
pub async fn question_card_stream(/* 参数不变 */) -> ... {
    // 伪代码：
    // spawn_fde_listener(project_id, &[EV_QUESTION_CARDS_CHANGED], |notify| async {
    //     Ok(Event::default()
    //         .event(EV_QUESTION_CARDS_CHANGED)
    //         .data("{}"))            // 固定空 payload，不经 DB
    // })
    // 重连回调不再重发队列（回放段恒空）
}
// 删除 question_queue_events 与 load_question_queue 调用链
```

---

## 调用关系

```
agent NOTIFY 信号 → PG LISTEN → question_card_stream 转发 question_cards_changed {}
                                        ↓
前端 useInterviewQuestions（步骤 06）/ PAD 收到 → 重拉 GET interview/questions
```

---

## 设计要点

1. **孤儿卡可见性是本次错乱根因的正面修复**：status=ask 且 message_id=NULL 的活卡原来在 GET 不可见、SSE 可见，两路口径不一致（实测安卓 3 vs web 1）；单真源后口径唯一。
2. **游标换 card_id 而非 COALESCE**：card_id 是主键恒在且递增，message_id 回填时机不定（回填后值也不同于卡 id），用主键做游标语义最干净；DTO 已有 cardId 字段，安卓文档本就建议渲染 key 换 cardId。
3. **SSE 零 DB 查询**：信号流不再查库富化，gateway 薄边界更薄；data 固定 `"{}"`，客户端不解析 payload。
4. **卡接口兼容**：路径/limit 语义不变，仅 after 游标含义变化 + 返回集多出孤儿卡——前端与安卓同步改（步骤 06/08）。
