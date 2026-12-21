# 023-wrapup-audit-gate：interview wrap-up 审计硬闸门

> 决策依据：`decisions/020-interview-wrapup-audit-gate.md`（Amends ADR-018 决策 7）
> 验证命令：`cargo check` → `cargo test` → `python .agents/skills/facai-selfcheck/scripts/selfcheck.py`

## 目标

`interview_question(status=wrap_up)` 出卡前内联强制执行完整性审计：AllClosed 才落卡；OpenGaps 拒绝出卡并返回缺口清单，让 agent 在客户在场时消化缺口后重试。硬拦截无逃生；不做每 N run 常规触发；interview 模式 run 收口审计维持跳过。

## 架构总览

```
src/agent/tools/interview_question.rs   ← [改] wrap_up 分支前置审计闸门（步骤 01，核心）
src/worker/runner.rs                    ← [改] INTERVIEW_SYSTEM_PROMPT 收敛段 + 收口审计跳过注释（步骤 02）
src/agent/auditor.rs                    ← [零改动] run_audit 直接复用（baseline_seal 同款调用方式）
src/agent/tools/baseline_seal.rs        ← [零改动] 内联审计同构参考件
src/agent/tools/mod.rs                  ← [零改动] ToolContext 已具备 db/llm/run_id/batch/turn
spec/agent-contract.md                  ← [改] interview_question 行 + 审计触发点表述（步骤 03）
src/test/agent/interview_question_tool.rs ← [改] 闸门用例（步骤 04）
```

**零新增**：无新表、无新端点、无新 DTO、无前端改动（QuestionCardDto status 值域不变，wrap_up 拒绝只是 error tool_result 进对话，PAD 无感知）；api-contract / database-contract 无改动。

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|----------|------|
| 01 | [01-interview-question-gate.md](./01-interview-question-gate.md) | interview_question 工具 wrap_up 审计闸门（含 description 更新） | 无 |
| 02 | [02-runner-prompt-and-comment.md](./02-runner-prompt-and-comment.md) | 访谈提示词收敛段补闸门引导 + runner 收口审计跳过注释修订 | 01（语义对齐，可并行开发） |
| 03 | [03-spec-contract-sync.md](./03-spec-contract-sync.md) | spec/agent-contract.md 同步 | 01、02 |
| 04 | [04-tests.md](./04-tests.md) | 闸门用例（OpenGaps 拒绝 / AllClosed 落卡 / 无注入拒绝 / ask·listen 不触发） | 01 |
| 05 | [05-verify.md](./05-verify.md) | 全量验证收口 | 全部 |

## 依赖关系图

```
01 interview_question 闸门 ─────────┬─→ 03 spec 同步 ─┐
02 runner 提示词/注释（可并行）──────┤                 ├─→ 05 全量验证
                                    └─→ 04 测试 ──────┘
```

## 约定（继承 coding-rule.md）

- 依赖方向：改动全落在 agent / worker 层，不触碰 shared 底座与 gateway
- 复用铁律：审计执行体 `auditor::run_audit`、缺口渲染 `audit_domain::render_gap_list`、`GateStatus` 三态语义、ToolContext 注入点全部复用，零造轮子
- 错误处理：审计失败/拒绝一律 `ToolResult::error` 进对话纠偏（baseline_seal 同款），不 fail run、不 panic
- 注释中文、`//!` 模块头说明"为什么"；被推翻的 ADR-018 决策 7 旧表述物理替换不留尸体
