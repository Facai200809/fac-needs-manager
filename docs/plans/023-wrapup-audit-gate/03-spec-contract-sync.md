# 步骤 03：spec/agent-contract.md 同步

> 文件：`spec/agent-contract.md`
> 依赖：步骤 01、02

---

## 目标

行为契约反映 ADR-020 闸门语义。api-contract / database-contract 核过无改动（无新端点/新表/DTO 变化），仅 agent-contract 需同步。

---

## 模块结构

```
spec/agent-contract.md   [改] 三处：interview_question 行、完整性审计段触发点、访谈模式段
```

---

## 核心定义

### 1. interview_question 工具行（表格内，现 L20）

把「工具只做结构校验，wrap_up 的七维覆盖判据在提示词与 description 双重约束（收敛误判兜底是人工否决回弹，题卡时间序权威）」替换为：

```
…工具做结构校验 + wrap_up 审计硬闸门（ADR-020）：status=wrap_up 时内联强制执行
auditor::run_audit——AllClosed 才落卡；OpenGaps → error 附缺口清单（render_gap_list，
拒绝文本即行动清单：按缺口出题卡/requirement_write 补条目后重试，硬拦截无逃生）；
Skipped（无 open 基线/条目为空）与 NoAudit → error 拒绝出卡；审计 Err → error 不落卡
不 fail run；闸门在落库前——拒绝的收尾卡不进题卡表不进 checkpoint 历史，审计记录
照常落库存档；ask/listen 不触发审计
```

### 2. 完整性审计段「触发」条目（现 L59）

在触发点①②之后补触发点③，并修订 interview 跳过表述：

```
③ interview_question 工具 status=wrap_up 时内联强制执行（ADR-020：interview 审计
前置为 wrap-up 出卡硬闸门，缺口在客户在场时消化——业务背景：原唯一触发点
baseline_seal 发起时一线客户经理已离场，缺口问卷只能一级交付代答）。触发点①对
interview 模式仍整体跳过（短 run 成本否决维持，闸门否决被 ADR-020 推翻）；审计 Err
在触发点③转 error 结果进对话（模型可重试），不 fail run
```

### 3. 访谈模式段（L40-L46 区域）

「模式装配」条目的 INTERVIEW_SYSTEM_PROMPT 描述补一句：收敛判据（决策 6 双判据）是软引导，wrap_up 落卡由审计闸门硬保证（ADR-020）；「题卡闭合」条目无改动。

---

## 调用关系

```
ADR-020 决策 ──→ spec/agent-contract.md（本步骤）
             └→ runner.rs 注释 / interview_question.rs 模块头（步骤 01/02 已带）
api-contract.md     ── 核对零改动（QuestionCardDto 值域/端点/事件均不变）
database-contract.md ── 核对零改动（completeness_audits / gap_items / 题卡表均已有）
```

---

## 设计要点

1. **契约即唯一语义权威**：步骤 01/02 的代码注释写"为什么"，契约写"是什么"——闸门的四态结果（AllClosed 落卡 / OpenGaps 缺口清单 / Skipped+NoAudit 拒绝 / Err 重试）在契约行完整可查，编码阶段以契约为准。
2. **触发点③单独编号**：ADR-015 的触发点①②是既有编号，interview 闸门是第三个确定性触发点，编号化便于后续契约/自检引用，不与①的"interview 整体跳过"混写造成语义打架。
