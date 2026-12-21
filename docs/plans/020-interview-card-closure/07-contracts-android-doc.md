# 步骤 07：契约同步 + 安卓文档更新

> 文件：`spec/agent-contract.md`、`spec/api-contract.md`、`docs/android-api-guide.md`
> 依赖：步骤 01–06

---

## 目标

spec 行为契约与新机制对齐；安卓接入文档更新题卡闭合与 DTO 变更，跑 selfcheck 全绿。

---

## 契约变更点

```text
agent-contract.md：
├── ToolRegistry interview() 四件 → 五件（+interview_answer）
├── interview_question 行：写 interview_question_cards 表行 + tool_result JSON 带 id；
│   删除"每轮重发完整队列"队列语义描述；wrap_up 判据描述保留
├── 新增 interview_answer 行：input {answers:[{cardId, answer}]}，answer 必填非空须来自
│   输入内容；闭合 = 行置 answered + answer_summary 落库，不可撤销；终态拒绝 error 可读；
│   闭合 NOTIFY EV_QUESTION_CARD
└── 数据库契约（database-contract 若有题卡段）：新增 interview_question_cards 表条目

api-contract.md：
├── question_card_updated：payload {messageId} → {cardId, messageId}；出卡与闭合共用；
│   gateway 重查题卡表（不再解析消息）
├── GET /interview/questions：数据源题卡表全量（含 answered 真实状态），
│   DTO +cardId +answerSummary（skip_serializing_if null）；after 游标语义不变
└── SSE /stream/questions 回放段：未闭合 ask 卡 + 最近 wrap_up 卡（快照推导语义删除）
```

安卓文档（docs/android-api-guide.md）：

```text
├── 题卡 DTO 新增 cardId / answerSummary 字段说明（messageId 保留兼容）
├── "已回答"语义说明：真实状态（status=answered），不再随队列快照消失；
│   PAD 可据 answerSummary 渲染答案摘要
├── SSE 回放段新语义：未闭合队列（闭合的卡不再回放，历史走 GET）
└── 无新端点、无新事件类型——安卓既有消费模式不变
```

## 验收

1. `cargo check && cargo test` 全绿
2. `/facai-selfcheck` 全绿（契约同步无 FAIL/WARN 遗留）
3. 手工冒烟：创建 interview 项目 → 上报片段出卡 → 上报可回答片段 → 模型调 interview_answer → GET 历史显示 answered + 摘要、SSE 重放不含该卡
