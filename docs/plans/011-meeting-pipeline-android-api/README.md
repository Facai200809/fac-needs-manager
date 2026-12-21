# 011：安卓云会议接入——纪要前置管线 + 问卷单条闭合 + run 串行

> 决策依据：`decisions/017-meeting-pipeline-android-api.md`
> 验证命令：`cargo check && cargo test`，`python .agents/skills/facai-selfcheck/scripts/selfcheck.py`

## 目标

打通安卓云会议 App 接入：录音转写片段上行 → 会议纪要总结 → 实时驱动现有需求管线；问卷支持条目级闭合（禁止强制置 skipped），未闭合问卷进入新输入上下文并开放模型代答工具；同项目 run 严格串行（不打断 running、禁止并行）；安卓端走静态 token 保护的移动端点组 + 问卷专用 SSE。

**本计划不含前端改动**：前端整卷提交与新条目级提交端点完全兼容（旧调用 = 一次提交全部条目），SSE 事件 payload 不变。

## 架构总览

```
安卓 App                                   前端（不变）
  │ POST /api/mobile/projects/{id}/meeting/transcript   │ 现有 /api/* 路由
  │ GET  /api/mobile/projects/{id}/stream/questionnaires│
  │ POST /api/mobile/projects/{id}/questionnaires/{rid}/submit（同 handler）
  ▼ 静态 token 中间件（gateway/auth.rs，仅 /api/mobile 强制）
┌─────────── gateway ───────────┐
│ api/meeting.rs  片段上行落库    │
│ sse.rs  通用 LISTEN 助手（抽出）│
│ api/questionnaire.rs 条目级提交 │
└──────────────┬────────────────┘
               │ 队列（queue trait）
               ▼
┌─────────── worker ────────────┐
│ queue.rs  claim 同项目互斥 SQL  │
│ runner.rs  Start/Resume/Summarize│
│   Summarize → agent::summarizer │
│   → WorkspaceFs 纪要文件累积     │
│   → 用户消息投影 → Start        │
│ questionnaire.rs  摘要聚合扩展   │
└──────────────┬────────────────┘
               ▼
┌─────────── agent ─────────────┐
│ summarizer.rs  纪要执行体       │
│ tools/questionnaire_answer.rs  │
└──────────────┬────────────────┘
               ▼
┌─────────── shared ────────────┐
│ questionnaire_domain.rs 条目闭合│
│ models/meeting_fragment.rs     │
│ config（api-token / summarizer-model）│
└───────────────────────────────┘
```

最终文件结构（新增/改动）：

```
src/
├── shared/
│   ├── config.rs                        [改] gateway.api-token、llm.summarizer-model
│   ├── events.rs                        [改] notify_questionnaire_round 助手下沉
│   ├── questionnaire_domain.rs          [新] 条目闭合 + 轮次自动收口领域服务
│   └── models/
│       ├── meeting_fragment.rs          [新] 片段实体
│       ├── questionnaire_item.rs        [改] answer_source 列
│       └── agent_run_job.rs             [改] JobKind::Summarize
├── agent/
│   ├── summarizer.rs                    [新] 纪要总结执行体
│   └── tools/
│       ├── questionnaire_answer.rs      [新] 代答闭合工具
│       └── mod.rs                       [改] 注册
├── worker/
│   ├── runner.rs                        [改] Summarize 分支 + Start digest 扩展
│   └── questionnaire.rs                 [改] summarize_open_rounds、notify 下沉委托
├── gateway/
│   ├── mod.rs                           [改] /api/mobile 路由组 + route_layer
│   ├── auth.rs                          [新] 静态 token 中间件
│   ├── sse.rs                           [改] LISTEN 循环抽公共助手 + 问卷专用流
│   └── api/
│       ├── meeting.rs                   [新] 片段上行端点
│       └── questionnaire.rs             [改] 条目级提交（单一收口点改造）
├── migration/
│   ├── m20251210_000001_meeting_fragments.rs  [新]
│   └── mod.rs                           [改] 登记
├── shared/schema/api.rs                 [改] MeetingTranscriptIn/Ack、SubmitAck 扩展、answerSource
└── test/
    ├── shared/questionnaire_domain.rs   [新]
    ├── worker/queue_serialization.rs    [新]
    ├── agent/summarizer_flow.rs         [新]
    ├── agent/questionnaire_answer_tool.rs [新]
    ├── gateway/meeting_api.rs           [新]
    └── gateway/questionnaire_partial_submit.rs [新]
```

## 步骤索引

| 步骤 | 文件 | 内容 | 依赖 |
|------|------|------|------|
| 01 | [01-foundation.md](./01-foundation.md) | 配置项、JobKind::Summarize、迁移（片段表 + answer_source）、实体 DTO、事件助手下沉 | 无 |
| 02 | [02-questionnaire-domain.md](./02-questionnaire-domain.md) | 条目闭合领域服务 + 提交端点条目级化 + 轮次自动收口 | 01 |
| 03 | [03-run-serialization.md](./03-run-serialization.md) | claim SQL 同项目互斥（串行的唯一闸口） | 无（可与 02/04 并行） |
| 04 | [04-summarizer.md](./04-summarizer.md) | agent 纪要总结执行体（对齐 translator 模式） | 01（可与 02/03 并行） |
| 05 | [05-worker-summarize-job.md](./05-worker-summarize-job.md) | Summarize job 分支：总结→纪要文件→消息投影→Start | 01 03 04 |
| 06 | [06-answer-tool-digest.md](./06-answer-tool-digest.md) | 代答闭合工具 + 未闭合问卷上下文注入 | 01 02 |
| 07 | [07-mobile-api.md](./07-mobile-api.md) | token 中间件 + 片段上行 + 移动提交路由 + 问卷专用 SSE | 01 02 |
| 08 | [08-contracts-verification.md](./08-contracts-verification.md) | 契约三件套 + ARCHITECTURE.md + 配置三处同步 + 全量验证 | 全部 |

## 依赖关系图

```
01 (地基)
├──► 02 问卷条目级闭合 ──► 06 代答工具 ─┐
├──► 04 纪要执行体 ──┐                  │
└──► 03 run 串行 ───┤                  │
                    ├──► 05 Summarize job ├─► 07 移动端点组 ─┬─► 08 契约与验证
                    └──► 07（token/DTO）                   │
02 ─────────────────────────────────────────► 07 ─────────┘
```

可并行：02 / 03 / 04（01 完成后）。

## 约定（继承 coding-rule.md）

- 依赖方向红线：shared 不反向依赖；gateway 不触 agent；队列 SQL 只在 shared/queue.rs
- 队列操作只走 queue trait；文件读写只走 WorkspaceFs；配置只在 shared/config.rs
- DTO 统一 camelCase；错误 `?` 上传 anyhow；日志 tracing 结构化字段；业务代码禁 unwrap/panic
- 注释中文、说"为什么"；新增配置三处同步（结构体 / 部署文档 / ARCHITECTURE.md）
- 测试归口 `src/test/`，按功能点拆文件
