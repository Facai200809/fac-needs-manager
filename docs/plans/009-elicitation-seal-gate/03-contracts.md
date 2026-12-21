# 步骤 03：spec 契约同步（009 范围）

> 文件：`spec/agent-contract.md`、`spec/api-contract.md`、`spec/database-contract.md`
> 依赖：步骤 01–02 完成后执行（契约描述的是已落地的行为）

---

## 目标

三件套反映定稿门禁与窗口②。审计常设化契约（审计者语义/两新表/audit_completed 事件）归 008 计划 06 步骤，本步骤不做。

---

## 各契约变更点

### agent-contract.md

| 位置 | 变更 |
|------|------|
| 工具表 ask_user 行 | purpose=baseline_seal 增加门禁前置：无全 closed 审计记录（NoAudit）或存在未闭合缺口（OpenGaps）→ error 附缺口清单引导补审；AllClosed 才出卷 |

### api-contract.md

| 位置 | 变更 |
|------|------|
| 新增接口组 | GET /api/projects/:id/audits、GET .../audits/:audit_id、POST .../gaps/:gap_id/close（DTO、404/400/幂等语义） |
| 定稿卷 submit | 409 语义补 AuditGate（审计门禁未通过，文案含缺口清单）；与既有 MissingArtifacts 并列 |

### database-contract.md

| 位置 | 变更 |
|------|------|
| 不变量 | seal 前置条件追加「存在全 closed 的 active 审计记录且无 open/asking 缺口」（可判定陈述） |

---

## 调用关系

```
步骤 01–02 代码落地 ──► 本步骤对照实现逐条同步 spec ──► facai-selfcheck 契约检查（步骤 04）
```

---

## 设计要点

1. **契约描述行为而非实现**：写"什么条件下拒绝/放行/闭合"，不写函数名与 JSON 组装细节
2. **不变量条目化**：seal 不变量是 selfcheck 确定性检查的输入，必须写成可判定的陈述句
3. 若同步过程中发现契约与代码冲突（实现遗漏或措辞分歧），按 facai-contract 方法论处理：最新决策（ADR-014 门禁双落点修订）为准，无法判断时停下来问用户
