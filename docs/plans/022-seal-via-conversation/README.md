# 022：基线定稿统一收口对话管线（废除 web 直触发旁路）

> 决策来源：[ADR-019 决策 1 修订版](../../../decisions/019-web-baseline-seal-and-card-reply.md)（2026-12-14 修订，推翻初版直触发方案）

## 目标

废除 web 直触发旁路（`JobKind::Seal` / `run_seal_job` / `POST /baselines/seal` / `EV_SEAL_REJECTED` 物理删除），基线定稿统一收口对话管线：看板按钮改预填对话指令，模型经 `ask_user` 出定稿确认卷 → 用户确认 → 调 `baseline_seal` 工具闭合，审计缺口作为 tool_result 回给模型自然迭代（修订意见/出题/改稿/重闭合）。同时给审计 prompt 注入合法条目 ID 清单防证据幻觉。

验证命令：`cargo test` 全绿 + `npm run build` 通过 + selfcheck FAIL=0。

## 架构总览

```
src/
├── agent/
│   ├── tools/
│   │   ├── mod.rs                  [改] interview() 补挂 AskUser + BaselineSeal
│   │   ├── ask_user.rs             [不改] purpose=baseline_seal 全模式可用（已验证 mode 解耦）
│   │   └── baseline_seal.rs        [不改] 确认卷守卫纯查 questionnaire_round，mode 无关
│   ├── auditor.rs                  [改] build_audit_prompt 注入合法条目 ID 清单
│   └── tools/...                   （interview 系统提示词若含"不定稿"约束 → 同步更新）
├── shared/
│   ├── events.rs                   [删] EV_SEAL_REJECTED
│   └── models/agent_run_job.rs     [删] JobKind::Seal 变体与映射
├── gateway/
│   ├── api/baselines.rs            [删] seal_baseline_endpoint + SealAcceptedDto
│   └── mod.rs                      [删] POST /baselines/seal 路由
└── worker/runner.rs                [删] run_seal_job + Seal 分支 + resolve 失败 Seal 分支

frontend/src/
├── api.ts                          [删] sealBaseline
├── hooks/useRequirementEvents.ts   [改] 删 seal_rejected 监听（保留 sealed/blocked）
├── pages/RequirementsPage.tsx      [改] 按钮改预填对话，删 sealing/rejected 结果卡
└── pages/ChatPage.tsx              [改] interview 模式右栏问卷页签（确认卷渲染路径）

src/test/
├── worker/runner_seal.rs           [删] 整文件（连同 mod.rs 登记）
├── gateway/baseline_seal_flow.rs   [删] seal 端点 3 用例
└── ...                             [增] interview 模式 seal 全链路用例

spec/api-contract.md                [改] 删端点行/seal_rejected 行，事件表更新
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|---------|------|
| 01 | [01-backend-remove-seal-job.md](./01-backend-remove-seal-job.md) | 物理删除直触发旁路（shared/gateway/worker + 测试） | 无 |
| 02 | [02-audit-prompt-id-whitelist.md](./02-audit-prompt-id-whitelist.md) | 审计 prompt 注入合法条目 ID 清单 | 无（可与 01 并行） |
| 03 | [03-interview-mode-seal-tools.md](./03-interview-mode-seal-tools.md) | interview 模式挂 ask_user + baseline_seal，系统提示词对齐 | 01 |
| 04 | [04-frontend-interview-confirm-volume.md](./04-frontend-interview-confirm-volume.md) | interview 模式右栏问卷/确认卷渲染路径 | 03 |
| 05 | [05-frontend-seal-button-prefill.md](./05-frontend-seal-button-prefill.md) | 看板定稿按钮改预填对话 + 删直触发前端残余 | 01（可与 03/04 并行） |
| 06 | [06-contract-and-verification.md](./06-contract-and-verification.md) | 契约同步 + 全量验收（cargo test / npm build / selfcheck） | 全部 |

## 依赖关系图

```
01 删旁路 ──────┬──→ 03 interview 挂工具 ──→ 04 确认卷渲染 ──┐
                │                                            ├──→ 06 契约+验收
02 审计 ID 清单 ─┤                                            │
                └──→ 05 前端按钮预填 ──────────────────────────┘
（01 与 02 可并行；05 仅依赖 01 的删除结论）
```

## 约定（继承 coding-rule.md）

- 依赖方向：worker→agent 合法（auditor 在 agent 层），gateway 永不直接调 LLM
- 错误处理：业务代码无 panic；错误向上传播
- 测试归口 `src/test/` 按功能点拆分；i64 字面量统一 `1i64`
- 注释与文档中文；废弃代码物理删除不留兼容层（文档废弃红线）
