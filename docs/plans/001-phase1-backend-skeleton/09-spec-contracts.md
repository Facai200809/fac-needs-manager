# 步骤 09：spec 行为契约初版

> 文件：`spec/agent-contract.md`、`spec/api-contract.md`、`spec/database-contract.md`
> 依赖：[步骤 02](./02-models-migrations.md)、[05](./05-agent-core.md)、[08](./08-gateway-api.md)（可与 07/08 并行起草，随实现收口）

---

## 目标

建立三件套行为契约初版，使 selfcheck 契约同步检查生效（消灭 WARN）。

---

## 模块结构

```
spec/
├── README.md              契约使用说明
├── agent-contract.md      run 状态机 / HITL 挂起恢复 / checkpoint 语义
├── api-contract.md        REST 端点 + SSE 事件 + DTO 清单
└── database-contract.md   表清单 / 标识符表（selfcheck 自动修补目标）
```

---

## 核心定义

各契约以"标识符 + 行为描述"表格为主体（selfcheck 自动修补按表追加行）：

```markdown
# spec/agent-contract.md（骨架）
| 标识符 | 行为描述 |
|-------|------|
| RunStatus | running/waiting/completed/failed/stopped/budget_exhausted 七态 |
| SuspendedCall | waiting 态挂起调用清单，存 agent_runs.state.suspended_calls |
| LoopEngine::run | 恢复 checkpoint → 循环 → 挂起/终止 → persist；Resume 空输入走 consume_and_replay |
| checkpoint | 消息 + run 状态同事务落库（domain-extra-rule §3） |
| ...（随代码落地追加，selfcheck 依 contract_identifier_pattern 自动补行） |

# spec/database-contract.md：八表标识符表（projects/requirements/clarifications/
#   requirement_sources/baselines/chat_messages/agent_runs/agent_run_jobs），迁移 Alias::new 表名自动登记
# spec/api-contract.md：端点 + DTO + SSE 事件（RunStarted/AgentDelta/AgentSuspended/RunFinished/RunFailed）
```

---

## 调用关系

```
selfcheck(contract_sync) ──源码变更──► 比对 spec_mapping：
  src/agent   → agent-contract.md
  src/gateway → api-contract.md
  src/shared  → database-contract.md
  缺失标识符 → auto_patch 追加占位行 → 人工/facai-contract 补语义
```

---

## 设计要点

1. **契约只写"对外承诺的行为"**，不写实现；每条可被 review 引用为基线
2. **database-contract 以表名为标识符**：与 config 的 `contract_identifier_pattern`（Alias::new 提取）对齐，自动修补即可用
3. **本步骤允许滞后收口**：契约随对应代码落地同步补，最终以步骤 10 验收时契约齐全为准

---

## 测试清单

- 无代码测试；验收方式：`selfcheck.py --fast` 中契约同步段无 WARN（步骤 10 验证）
