# 021-web-seal-and-card-single-source 实现计划

> 决策依据：`decisions/019-web-baseline-seal-and-card-reply.md`、`decisions/018` 决策 5 修订（2026-12-14 题卡单通道）

## 目标

走通 interview 线一级交付收口链路：web 端一键触发基线定稿（审计+事务守卫不减压给模型）、题卡数据收敛为 GET 单真源（消除安卓/web 未闭合卡数量错乱）、未闭合题卡可人工回复补答。验证命令：`cargo test` + `cargo check` + 前端 `npm run build`，行为契约见步骤 08。

## 架构总览

```
src/
├── shared/
│   ├── events.rs                    [改] +EV_SEAL_REJECTED；EV_QUESTION_CARD → 改名语义
│   │                                    为信号事件 question_cards_changed（无 payload）
│   ├── models/agent_run_job.rs      [改] JobKind +Seal
│   └── baseline_domain.rs           [改]（无改动，seal_baseline 复用）
├── agent/
│   ├── tools/interview_question.rs  [改] 出卡 NOTIFY 改信号事件
│   ├── tools/interview_answer.rs    [改] 闭合 NOTIFY 改信号事件
│   └── loop_engine.rs               [改] message_id 回填点 NOTIFY 改信号事件
├── gateway/
│   ├── api/baselines.rs             [改] +POST /baselines/seal（校验+入队）
│   ├── api/interview.rs             [改] list_question_cards 游标改 card_id、含孤儿卡；
│   │                                    删 load_question_queue
│   ├── sse.rs                       [改] question_card_stream 降级为信号转发
│   └── mod.rs                       [改] 注册 seal 路由
├── worker/
│   ├── runner.rs                    [改] JobKind::Seal 分支（审计→seal→事件）；
│   │                                    interview_open_cards_digest 不动
│   └── (queue.rs 不动，claim 同项目互斥天然串行)
├── test/
│   ├── gateway/baseline_seal_flow.rs [改] +web seal 端点用例
│   ├── gateway/interview_sse.rs     [改] 信号流用例重写
│   ├── gateway/interview_api.rs     [改] 游标/孤儿卡用例
│   └── worker/runner_seal.rs        [新] Seal job 执行体用例
frontend/src/
├── api.ts                           [改] listQuestionCards 游标改 cardId；+sealBaseline
├── hooks/useInterviewQuestions.ts   [重写] GET 单真源 + 信号重拉
├── hooks/useRequirementEvents.ts    [改] +seal_rejected / baseline_sealed 消费
├── components/InterviewQuestionsPanel.tsx [改] 未闭合 ask 卡 +「回复」按钮
├── pages/ChatPage.tsx               [改] 传 onReply 回调 → setPromptPrefill
└── pages/RequirementsPage.tsx       [改] 定稿提示卡 +「执行基线定稿」按钮与结果反馈
docs/android-api-guide.md            [改] 5.3/5.4/流程图按单通道语义重写
spec/api-contract.md                 [改] 步骤 08 契约同步
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|----------|------|
| 01 | 01-events-and-job-kind.md | shared 层：信号事件常量、JobKind::Seal、事件改名收口 | 无 |
| 02 | 02-agent-notify-signal.md | agent 层三处 NOTIFY 点改信号事件 | 01 |
| 03 | 03-gateway-questions-single-source.md | gateway：GET 单真源（card_id 游标+孤儿卡）+ SSE 信号流 | 01, 02 |
| 04 | 04-worker-seal-job.md | worker：Seal job 执行体（审计→seal→结果事件） | 01 |
| 05 | 05-gateway-seal-endpoint.md | gateway：POST /baselines/seal 端点 | 01, 04 |
| 06 | 06-frontend-card-single-source.md | 前端：题卡 GET 单真源 + 回复按钮 | 03 |
| 07 | 07-frontend-seal-ui.md | 前端：看板定稿按钮 + 结果提示卡 | 05 |
| 08 | 08-contract-and-docs.md | 契约同步 + android-api-guide 修订 + 全量验收 | 03~07 |

## 依赖关系图

```
01 ──┬──> 02 ──> 03 ──> 06
     ├──> 04 ──> 05 ──> 07
     └───────────────────> 08（汇总验收）
（02/04 可并行；03/05 可并行）
```

## 约定（继承 coding-rule.md / domain-extra-rule.md）

- 依赖方向：worker→agent（auditor 调用合法）；gateway 不碰 LLM（红线）
- 队列操作走 queue trait；入队经 `state.queue.enqueue(NewJob{...})`
- 错误 `?`/anyhow 向上传播；日志 tracing 结构化字段；禁止 unwrap/println
- DTO camelCase；`use crate::` 绝对路径；中文注释讲"为什么"
- 凡 `.eq()` 绑定 i64 列的字面量统一写 `1i64`（08P01 教训）
- notify_event 必须 inline await，禁止 tokio::spawn
