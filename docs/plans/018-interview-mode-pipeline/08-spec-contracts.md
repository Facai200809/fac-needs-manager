# 步骤 08：spec 行为契约同步

> 文件：`spec/agent-contract.md`、`spec/api-contract.md`、`spec/database-contract.md`
> 依赖：步骤 01-07 全部代码落地后执行（契约随代码走，facai-contract 方法论）

---

## 目标

三件套契约与代码同步：interview_question 工具契约、mobile 四端点契约、三处表结构变更。

---

## 各契约更新点

### agent-contract.md

```
+ 工具清单：+interview_question（ask/listen/wrap_up 三态，非挂起，成功即落题卡 tool_result）
+ 工具清单：interview 模式 registry 差异说明（移出 ask_user/baseline_create/baseline_query/
  baseline_seal/artifact_registry/questionnaire_answer/parse_document；保留四件）
+ 挂起语义：interview 模式不产生任何 SuspendedCall，run 永不在 waiting 停留（ADR-018 决策 1/2）
+ 系统提示词：双版本说明（SYSTEM_PROMPT / INTERVIEW_SYSTEM_PROMPT 按 project.mode 装配）
+ 收敛信号：wrap_up 前置条件（七维覆盖 + 边际 ≥3 轮 + 查漏题卡已出，ADR-018 决策 7）
```

### api-contract.md

```
+ POST /api/mobile/projects/{id}/interview/report      请求/响应/错误码/seq 规则
+ POST /api/mobile/projects/{id}/interview/recording   chunk 契约（seq 幂等覆盖、8MB 上限、120s 上限）
+ GET  /api/mobile/projects/{id}/stream/questions      SSE 事件（回放当前卡 + question_card_updated 实时）
+ GET  /api/mobile/projects/{id}/interview/questions   历史分页（after 游标、含已答卡）
~ POST /api/projects                                   请求体 +mode（interview 预置 open 基线语义）
~ GET  /api/projects/{id}/requirements                 sources[].fragment{seq,startSec,endSec}
```

### database-contract.md

```
~ projects：+mode TEXT DEFAULT 'questionnaire'、+speaker_map JSONB NULL
~ meeting_fragments：+start_sec/end_sec INT NULL、+segments JSONB NULL
+ recording_chunks 新表（列清单与索引：project_id+seq 唯一）
~ requirement_sources.kind 值域 +fragment
```

---

## 设计要点

1. **契约只写行为不写实现**：端点语义、值域、错误码、状态规则；函数签名/内部结构归 docs/plans
2. **interview 与 questionnaire 的行为分叉在契约中显式分节**：同一端点双模式语义（如 report 仅 interview、transcript 仅 questionnaire）必须可查，避免安卓端对接歧义
3. 完成后跑 `python .agents/skills/facai-selfcheck/scripts/selfcheck.py`——契约同步检查项（WARN 级）应清零
