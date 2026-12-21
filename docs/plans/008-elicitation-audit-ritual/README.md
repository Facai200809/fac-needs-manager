# 008：完整性审计常设化（ADR-015 机械层）

> 决策依据：`decisions/015-completeness-audit-ritual.md`（2026-12-08 Accepted）；分权与窗口语义见 `decisions/014-elicitation-separation-of-duties.md`
> 配套计划：`009-elicitation-seal-gate`（门禁与窗口——消费本计划产出的审计记录）

## 目标

把"完整性审计"从响应式能力升级为**带确定性触发的常设动作**（ADR-015 决策 1–7）：

1. batch 自然收口后自动执行七维审计（独立上下文 LLM 调用，无对话历史），审计记录落库
2. 缺口进登记表跨轮存活（`open → asking → closed`），每轮以 digest 注入执行者
3. SYSTEM_PROMPT 过程引导：七维自查 / 提案句式 / 缺口优先选题，减少撞线返工

**本计划不含定稿门禁与窗口②**——审计先行产出记录，消费端（ask_user 发起侧守卫、seal 兜底、audits 接口）在 009 计划落地；008 完成后系统即可运行（审计自动跑、缺口积累、提示词引导生效），定稿暂不受审计拦截。

验证命令：`cargo check && cargo test && cargo clippy -- -D warnings`，最后 `python .agents/skills/facai-selfcheck/scripts/selfcheck.py`。

## 架构总览

```
src/
├── migration/
│   └── m20251208_000001_audit_gap_tables.rs   [增] completeness_audits / gap_items 两表
├── shared/
│   ├── models/
│   │   ├── completeness_audit.rs              [增] 审计记录实体
│   │   ├── gap_item.rs                        [增] 缺口登记表实体
│   │   └── mod.rs                             [改] 登记
│   ├── audit_domain.rs                        [增] 七维常量/证据规则校验/落库对账/gate/digest
│   ├── events.rs                              [改] EV_AUDIT_COMPLETED 常量
│   └── schema/api.rs                          [改] AuditDto / GapDto（供 009 接口消费）
├── worker/
│   ├── auditor.rs                             [增] 审计者：独立上下文 LLM 调用 → 解析 → 落库
│   └── runner.rs                              [改] Completed 收口调审计 + build_session 注入审计 digest
│                                              [改] SYSTEM_PROMPT 过程引导段
└── test/
    ├── shared/audit_domain.rs                 [增] 证据规则/对账/gate/digest 用例
    ├── worker/auditor_flow.rs                 [增] 独立调用/解析重试/失败不拖垮收口
    └── worker/runner_audit.rs                 [增] 收口跑审计 + digest 注入
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|---------|------|
| 01 | [01-audit-gap-models.md](./01-audit-gap-models.md) | 审计记录/缺口登记表实体 + 迁移 | 无 |
| 02 | [02-audit-domain.md](./02-audit-domain.md) | shared 审计领域服务：七维/证据校验/对账/gate/digest | 01 |
| 03 | [03-auditor.md](./03-auditor.md) | worker 审计者：独立上下文 LLM 调用与落库 | 02 |
| 04 | [04-runner-integration.md](./04-runner-integration.md) | runner 收口编排 + 审计 digest 注入 + 事件 | 03 |
| 05 | [05-system-prompt.md](./05-system-prompt.md) | SYSTEM_PROMPT 过程引导段（ADR-015 决策 7） | 无（可并行） |
| 06 | [06-contracts.md](./06-contracts.md) | spec 同步：审计者语义/两新表/SSE 事件 | 01–05 |
| 07 | [07-acceptance.md](./07-acceptance.md) | 全量验收 | 06 |

## 依赖关系图

```
01 模型迁移 ──► 02 audit_domain ──► 03 auditor ──► 04 runner 编排 ──► 06 契约 ──► 07 验收
05 提示词（独立，可并行）────────────────────────────► 06

009 计划（门禁与窗口）依赖本计划 02 的 audit_domain，不在本计划内
```

## 约定（继承 coding-rule.md）

- 依赖方向：auditor/runner 归 worker，audit_domain/模型归 shared；无反向依赖
- 领域错误 thiserror（AuditError）；审计落库与 gap 对账同事务（domain-extra-rule §3 哲学）
- sea-orm 实体 shared/models，DTO shared/schema 且 camelCase；雪花 ID 经 base.rs 既有生成器（53 位布局）
- 注释中文说明"为什么"；公开接口 `///` 文档注释

## 明确不做（边界）

- **不做辩论式圆桌**：审计者 = 单次独立 LLM 调用（ADR-014 否决多角色编排）
- **不做定稿门禁与窗口②**：gate_status 只作为数据函数提供，ask_user/seal 消费与 audits 接口归 009
- **LLM trait 不动**：审计者复用 `chat_stream`（空工具列表），不新增 chat_once
- **不做审计维度领域扩展**：七维为通用件（ADR-015），领域维度修订走 ADR
