# 009：定稿门禁与窗口②（ADR-014 消费层）

> 决策依据：`decisions/014-elicitation-separation-of-duties.md`（2026-12-08 Accepted，收敛门禁双落点）
> 前置计划：`008-elicitation-audit-ritual`（审计常设化）——本计划消费其 02 步骤产出的 `audit_domain`（gate_status / close_gap）与两实体

## 目标

把审计记录接入收敛决策与用户否决面：

1. **定稿门禁双落点**：① 发起侧——`ask_user(purpose="baseline_seal")` 无全 closed 审计记录时拒绝出卷并附缺口清单引导补审；② 执行侧——`seal_baseline` 事务内兜底校验防旁路；③ 定稿卷 submit AuditGate → 409 文案
2. **窗口②**：审计报告用户可复核——gateway 审计列表/详情 + 缺口带依据闭合（note 必填）接口，前端 UI 归前端计划

验证命令：`cargo check && cargo test && cargo clippy -- -D warnings`，最后 `python .agents/skills/facai-selfcheck/scripts/selfcheck.py`。

## 架构总览

```
src/
├── shared/
│   └── baseline_domain.rs         [改] BaselineError::AuditGate + seal_baseline 兜底校验
├── agent/
│   └── tools/ask_user.rs          [改] purpose=baseline_seal 发起侧门禁守卫（启用 ctx.db）
├── gateway/
│   ├── api/audits.rs              [增] 审计列表/详情/缺口驳回闭合
│   ├── api/mod.rs                 [改] 路由注册
│   └── api/questionnaire.rs       [改] 定稿卷 submit AuditGate → 409 文案
└── test/
    ├── common/mod.rs              [改] seed_all_closed_audit 复用 fixture
    ├── agent/baseline_tools.rs    [改+增] baseline_seal 门禁用例
    ├── shared/baseline_domain.rs  [改+增] seal 兜底用例（既有 seal 用例补审计种子）
    ├── gateway/baseline_seal_flow.rs [改+增] AuditGate 409 用例
    └── gateway/audits_api.rs      [增] 接口用例
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|---------|------|
| 01 | [01-seal-gate.md](./01-seal-gate.md) | ask_user 发起侧守卫 + seal 兜底 + 409 文案 | 008/02 |
| 02 | [02-audits-api.md](./02-audits-api.md) | gateway 审计接口与窗口②驳回 | 008/02（可与 01 并行） |
| 03 | [03-contracts.md](./03-contracts.md) | spec 同步：ask_user 门禁/audits 接口/409/seal 不变量 | 01–02 |
| 04 | [04-acceptance.md](./04-acceptance.md) | 全量验收 | 03 |

## 依赖关系图

```
008/02 audit_domain（gate_status / close_gap）
        ├─► 01 定稿门禁 ─┐
        └─► 02 audits 接口 ─┴─► 03 契约 ──► 04 验收
```

## 约定（继承 coding-rule.md）

- 领域错误 thiserror（BaselineError 扩展 AuditGate），gateway 409 沿 `(StatusCode, String)` 元组风格
- seal 兜底校验在 seal 事务内、既有闭合纪律/产物守卫之前（007 计划 MissingArtifacts 同构）
- 注释中文说明"为什么"；公开接口 `///` 文档注释

## 明确不做（边界）

- **不做前端改动**：审计卡/驳回 UI 归前端计划（不入自检）；定稿 409 走既有问卷页签错误展示通道
- **窗口①零新机制**：提案复用 ask_user 挂起通道，不新增确认类模型工具（domain-extra-rule §5 红线）
- **不加 gap 相关 SSE 事件**：close 后前端经拉取/下次审计事件刷新
