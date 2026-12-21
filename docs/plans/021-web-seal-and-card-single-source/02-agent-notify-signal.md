# 步骤 02：agent 层——题卡 NOTIFY 三处切换为信号事件

> 文件：`src/agent/loop_engine.rs`、`src/agent/tools/interview_question.rs`、`src/agent/tools/interview_answer.rs`
> 依赖：[步骤 01](./01-events-and-job-kind.md)（EV_QUESTION_CARDS_CHANGED 常量）

---

## 目标

题卡生命周期三处 NOTIFY（出卡落库回填 / 出卡工具 / 闭合工具）统一改为无 payload 信号事件，删除按 id 重查推整卡的 gateway 配合语义。

---

## 模块结构

```
src/agent/
├── loop_engine.rs              [改] ~L489-546 message_id 回填点
├── tools/interview_question.rs [改] 出卡 NOTIFY（如有）
└── tools/interview_answer.rs   [改] ~L140 闭合 NOTIFY
```

---

## 核心定义

三处调用点统一为同一形态（伪代码）：

```rust
// 出卡：LoopEngine 题卡 tool_result 消息落库 + message_id 回填后（回填逻辑不变）
notify_event(db, &RunEvent {
    project_id,
    kind: EV_QUESTION_CARDS_CHANGED.to_string(),
    payload: serde_json::json!({}),   // 无 payload：信号不带数据
}).await?;

// 闭合：interview_answer 闭合写表后，同款信号（原 EV_QUESTION_CARD payload {messageId} 删除）
// 出卡工具若另有 NOTIFY 点，同款替换
```

---

## 调用关系

```
interview_question 出卡 → LoopEngine 落库回填点 NOTIFY 信号
interview_answer 闭合 → 工具内 NOTIFY 信号
        ↓ PG NOTIFY fde_events
gateway sse.rs（步骤 03）→ SSE question_cards_changed → 前端/PAD 重拉 GET
```

---

## 设计要点

1. **回填点仍回填**：message_id 回填逻辑（卡行 id 写回消息 JSON）不动——GET 语义不再依赖它可见性，但 DTO.messageId 字段与游标兼容保留。
2. **信号允许丢**：丢信号只损失一次实时刷新，客户端 SSE 重连 onopen 重拉 GET 兜底（步骤 03/06），与既有"信号允许丢，回放+GET 兜底"哲学一致。
3. **旧事件名物理删除**：EV_QUESTION_CARD 常量与三处调用点切换在本步骤全部完成，不留双事件并存。
