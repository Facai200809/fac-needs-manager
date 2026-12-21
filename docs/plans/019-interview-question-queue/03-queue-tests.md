# 步骤 03：队列形态测试矩阵

> 文件：`src/test/agent/interview_question_tool.rs`、`src/test/shared/interview_domain.rs`、`src/test/gateway/interview_sse.rs`
> 依赖：[步骤 01](./01-queue-semantics.md)、[步骤 02](./02-queue-replay.md)

---

## 目标

队列形态行为固化：多卡出题、快照重发、过期卡自愈、回放快照、折叠兼容。

---

## 用例清单

```
interview_question_tool（agent 层）
+ 一轮内连续调用 3 次 → 3 张独立题卡消息（互不影响、各自 NOTIFY）
+ ask 卡缺 main → error 结果（既有校验回归）
+ wrap_up 卡仍受 main 校验约束

interview_domain（shared 层）
+ latest_queue_cards：同 batch 多张卡 → 全量返回
+ latest_queue_cards：跨 batch → 只返回最近 batch 的卡
+ latest_queue_cards：最近 run 无卡（纯 listen/纯消化）→ 跳过取上一非空快照
+ latest_queue_cards：全部 run 均无卡 → 空数组（不 panic，全量卡保持 answered=false）
+ latest_queue_cards：最近 batch 含 wrap_up 卡 → 进入快照
+ mark_answered：不在快照中的历史卡 → answered=true
+ mark_answered：wrap_up 卡恒 answered=false
+ latest_queue_cards：空输入 → 空数组（不 panic）

interview_sse（gateway 层）
+ 回放段发出 N 张卡（N>1）事件序完整
+ 重连回调发出队列快照（非单卡）
+ 实时段单卡推送回归不变
+ GET /interview/questions 倒序含跨 run 全部卡（含已答卡）

runner/折叠兼容
+ 多卡 run 的历史经 compact_interview_history 后 ToolUse/ToolResult 配对完整
  （折叠只动 User 片段消息，队列卡不受影响——回归确认）
```

---

## 设计要点

1. **过期卡自愈是提示词行为**，无法单测断言（LLM 行为），由步骤 04 文档 + 人工验收覆盖；测试矩阵只固化机械行为（分组、多卡、配对）
2. **折叠兼容用例是安全网**：队列形态下单 run 卡数变多，ToolUse/ToolResult 配对完整性风险随卡数上升，必须有回归用例钉住（DeepSeek 400 历史教训）
