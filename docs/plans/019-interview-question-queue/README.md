# 019：访谈题卡队列形态（ADR-018 队列修订）

> Supersedes 实现：`docs/plans/018-interview-mode-pipeline/`（已编码落地，本计划为其增量修订）
> 决策依据：ADR-018 修订记录 2026-12-11 队列形态条目

## 目标

把"提词器形态"（一 run 一卡、回放当前卡）升级为"队列形态"：一轮 run 出多张卡、每轮重发完整待问队列快照、SSE 回放段改为队列快照。客户经理自由聊天自主把控节奏，从队列扒拉提问；过期问题自愈消失。

验证命令：`cargo check && cargo test` 全绿。

## 现状锚点（已落地代码，本计划只改以下位置）

```
src/worker/runner.rs                [改] INTERVIEW_SYSTEM_PROMPT 出题段（第 71 行起）
src/agent/tools/interview_question.rs [改] description 出题约束
src/gateway/sse.rs                  [改] question_card_stream 回放段（第 278 行起）
src/shared/interview_domain.rs      [改] +latest_queue_cards 查询助手
src/test/agent/interview_question_tool.rs  [改] 多卡用例
src/test/gateway/interview_sse.rs   [改] 队列回放用例
src/test/shared/interview_domain.rs [改] 快照分组用例
docs/android-api-guide.md           [改] 提词卡章节 → 队列视图章节
```

## 步骤索引

| 步骤 | 文件 | 内容 | 依赖 |
|------|------|------|------|
| 01 | [01-queue-semantics.md](./01-queue-semantics.md) | 出题约束改写：每卡一 main、一轮多卡、快照重发 | - |
| 02 | [02-queue-replay.md](./02-queue-replay.md) | SSE 回放段改队列快照 + latest_queue_cards 助手 | 01 |
| 03 | [03-queue-tests.md](./03-queue-tests.md) | 队列形态测试矩阵 | 01, 02 |
| 04 | [04-android-doc.md](./04-android-doc.md) | 安卓文档队列视图更新 | 02 |

```
01 ──► 02 ──► 04
 │      └──► 03
```

## 约定

继承 coding-rule.md；计划 018 全部基础设施（题卡 = tool_result JSON、EV_QUESTION_CARD、GET 分页、折叠、校准）不变，本计划不新增端点、不新增表、不新增事件类型。
