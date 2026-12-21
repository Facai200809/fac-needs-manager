# 计划 020：访谈题卡闭合机制（问卷同款）

> 依据：ADR-018 修订记录 2026-12-11「闭合机制修订」（decisions/018-interview-mode-pipeline.md）
> 验证命令：`cargo check && cargo test`

## 目标

题卡从「队列快照重发 + answered 读侧推导」改为问卷同款「真实状态表 + 显式闭合工具 + 摘要注入引导」：新增 `interview_question_cards` 状态表与 `interview_answer` 闭合工具（答案摘要必填），未闭合题卡注入上下文，`answered` 改为真实状态；废除「每轮重发完整队列」提示词约束与 `latest_queue_cards`/`mark_answered` 读侧推导。

## 架构总览

```
src/
├── migration/
│   ├── m20261211_000019_interview_cards.rs   ← 建表 interview_question_cards + 旧卡消息回填
│   └── mod.rs                                ← 注册迁移
├── shared/
│   ├── models/
│   │   ├── interview_question_card.rs        ← 实体（status: ask/listen/wrap_up/answered）
│   │   └── mod.rs                            ← 注册实体
│   ├── interview_domain.rs                   ← QuestionCard JSON +id 字段；card_to_dto 组装；退役 latest_queue_cards/mark_answered
│   └── schema/api.rs                         ← QuestionCardDto +cardId +answerSummary
├── agent/
│   ├── tools/
│   │   ├── interview_answer.rs               ← 新闭合工具（answers[{cardId, answer}]，摘要必填）
│   │   ├── interview_question.rs             ← 出卡写表（tool_result JSON 增 id）；description 改写
│   │   └── mod.rs                            ← ToolRegistry::interview() 注册 interview_answer
│   └── loop_engine.rs                        ← persist 落库点：UPDATE 卡行 message_id + NOTIFY {cardId, messageId}
├── worker/
│   └── runner.rs                             ← 未闭合题卡摘要注入 + INTERVIEW_SYSTEM_PROMPT 改写（废除重发队列）
└── gateway/
    ├── sse.rs                                ← 回放/重连/实时改查题卡表
    └── api/interview.rs                      ← GET 历史改查题卡表（after=message_id 游标不变）
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|----------|------|
| 01 | [01-card-table-migration.md](./01-card-table-migration.md) | 建表迁移 + 实体 + 旧卡回填 | 无 |
| 02 | [02-card-domain-dto.md](./02-card-domain-dto.md) | QuestionCard +id、DTO 扩展、组装点改造、退役推导函数 | 01 |
| 03 | [03-interview-answer-tool.md](./03-interview-answer-tool.md) | interview_answer 闭合工具 + interview_question 写表 + NOTIFY 改造 | 01, 02 |
| 04 | [04-digest-injection-prompt.md](./04-digest-injection-prompt.md) | 未闭合题卡摘要注入 + 两处提示词改写 | 02, 03 |
| 05 | [05-gateway-read-path.md](./05-gateway-read-path.md) | SSE 回放/实时/重连 + GET 历史改查表 | 01, 02 |
| 06 | [06-tests.md](./06-tests.md) | 测试改造与新增 | 01–05 |
| 07 | [07-contracts-android-doc.md](./07-contracts-android-doc.md) | spec 契约同步 + 安卓接入文档更新 | 01–06 |

依赖图（03/05 可并行）：

```
01 ──> 02 ──> 03 ──> 04 ──> 06 ──> 07
              └──> 05 ──────┘
```

## 约定（继承 coding-rule / domain-extra-rule）

- 依赖方向 shared ← agent/gateway/worker；IO 编排不进 shared
- 题卡闭合写路径收口在 `interview_answer` 单点（状态流转校验内聚工具层，同 questionnaire_answer 哲学）
- 工具内 DB 访问经 `ctx.db()`，禁止自建连接（domain §契约）
- 迁移表名/列名用 `Alias::new` 书写；雪花 ID ≤53 位
- 题卡 tool_result JSON 不可变语义不变（消息历史是上下文闭环载体，状态以表为权威）
