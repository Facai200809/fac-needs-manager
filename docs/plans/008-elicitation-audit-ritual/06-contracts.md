# 步骤 06：spec 契约同步（008 范围）

> 文件：`spec/agent-contract.md`、`spec/database-contract.md`、`spec/api-contract.md`
> 依赖：步骤 01–05 完成后执行（契约描述的是已落地的行为）

---

## 目标

三件套反映审计常设化后的新行为。定稿门禁/audits 接口契约变更归 009 计划 03 步骤，本步骤不做。

---

## 各契约变更点

### agent-contract.md

| 位置 | 变更 |
|------|------|
| 新章节「完整性审计（ADR-015）」 | 审计者独立上下文（输入白名单：条目+溯源+已闭合缺口，**无对话历史**）；batch Completed 收口自动执行；失败降级不 fail run；七维清单、closed 必须给 evidenceIds 且须为 requirement 条目 ID |
| 工具表 workspace_files/相关行 | 补审计摘要 digest 注入语义（执行者上下文含最近审计与 open 缺口清单） |

### database-contract.md

| 位置 | 变更 |
|------|------|
| 新表 | completeness_audits（字段/索引/status 语义 active\|replaced）、gap_items（open\|asking\|closed、close_note 即用户依据） |
| 不变量 | 审计落库与 gap 对账同事务；审计记录只增不删（replaced 不物理删除）；gate/digest 只认 active 记录 |

### api-contract.md

| 位置 | 变更 |
|------|------|
| SSE 事件表 | audit_completed（payload: auditId / closedCount / gapCount / gate） |

---

## 调用关系

```
步骤 01–05 代码落地 ──► 本步骤对照实现逐条同步 spec ──► facai-selfcheck 契约检查（步骤 07）
```

---

## 设计要点

1. **契约描述行为而非实现**：写"审计何时发生、输入含什么、失败什么后果"，不写函数名与 JSON 组装细节
2. **不变量条目化**：database-contract 的不变量是 selfcheck 确定性检查的输入，必须写成可判定的陈述句
3. 若同步过程中发现契约与代码冲突（实现遗漏或措辞分歧），按 facai-contract 方法论处理：最新决策（ADR-015）为准，无法判断时停下来问用户
