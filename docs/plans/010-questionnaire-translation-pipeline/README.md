# 010：问卷人话化翻译流水线

> 依据：ADR-016（decisions/016-questionnaire-translation-pipeline.md）
> 验证命令：`cargo check` && `cargo test` && `python .agents/skills/facai-selfcheck/scripts/selfcheck.py --fast`

## 目标

在 ask_user 出卷边界收口插入正向翻译者：主 Agent 仍专业出题（checkpoint / SuspendedCall 契约不动），翻译者把专业题面人话化后落双版本题面；答卷提交时选择题按选项下标直映射回原版选项、自由文本原话透传，前端回显人话版。产物与条目链路零改动。

## 架构总览

```
src/
├── migration/
│   └── m20251209_000001_questionnaire_display_columns.rs   [01] questionnaire_items 加 3 列
├── shared/
│   ├── models/questionnaire_item.rs                        [01] 实体加字段
│   ├── config.rs                                           [02] LlmConfig 加 translator-model
│   └── schema/api.rs                                       [04] QuestionnaireItemOut 加 3 字段
├── agent/
│   └── translator.rs                                       [02] 翻译者执行体（新模块，仿 auditor.rs）
├── worker/
│   ├── runner.rs                                           [03] 挂起路径调翻译者
│   └── questionnaire.rs                                    [03] QuestionDraft/Snapshot 扩展 + 落列
├── gateway/
│   └── api/questionnaire.rs                                [04] 答案直映射 + display_answer 落库
└── test/
    ├── agent/translator_flow.rs                            [02/06] 翻译成功/校验失败回退
    ├── worker/questionnaire_writer.rs                      [03/06] display 列落库
    └── gateway/questionnaire_submit_map.rs                 [04/06] 直映射语义
frontend/src/
├── types.ts                                                [05] QuestionnaireItem 加字段
├── pages/ChatPage.tsx                                      [05] roundToAskCall 取 display 版
└── components/AnsweredRoundCard.tsx                        [05] 回显 display 版（fallback 原版）
spec/                                                       [06] database/api 契约同步
```

## 步骤索引

| 步骤 | 文件 | 内容 | 依赖 |
|------|------|------|------|
| 01 | [01-display-columns.md](./01-display-columns.md) | 迁移加 display_question / display_options / display_answer 三列 + 实体字段 | 无 |
| 02 | [02-translator-module.md](./02-translator-module.md) | agent 层翻译者：人话化 LLM 调用 + 结构校验 + 重试回退 + translator-model 配置 | 无（可与 01 并行） |
| 03 | [03-worker-suspend-integration.md](./03-worker-suspend-integration.md) | runner 挂起路径接入翻译者，出卷落双版本题面 | 01、02 |
| 04 | [04-gateway-answer-mapping.md](./04-gateway-answer-mapping.md) | DTO 出参扩展 + 提交侧下标直映射 + display_answer 落库 | 01 |
| 05 | [05-frontend-display-fallback.md](./05-frontend-display-fallback.md) | 前端题面/答案取 display 版，缺省 fallback 原版 | 04 |
| 06 | [06-contracts-and-verification.md](./06-contracts-and-verification.md) | spec 契约同步 + 全量测试 + 自检验收 | 01–05 |

## 依赖关系

```
01 ──────┬──→ 03 ──────┬──→ 06
02 ──────┘             │
01 ──→ 04 ──→ 05 ──────┘
```

01 与 02 可并行。

## 约定（继承 coding-rule.md）

- 依赖方向：translator 归 agent 层（worker→agent 合法，gateway 永不触 LLM）；映射助手归 gateway（单消费者，不上浮 shared）
- sea-orm 实体放 shared/models，DTO 放 shared/schema，两者分离；DTO `camelCase`
- 错误一律 `?` 上传；翻译失败是增强层故障——降级日志 + 回退原版，禁止 fail run
- 注释中文、说明"为什么"；测试归口 src/test/ 按功能点拆文件
