# 步骤 02：runner 访谈提示词与收口审计注释修订

> 文件：`src/worker/runner.rs`
> 依赖：步骤 01（语义对齐；文件层面无冲突，可并行开发）

---

## 目标

提示词与注释层同步 ADR-020 语义：访谈提示词补 wrap_up 闸门引导；收口审计跳过点注释的 ADR 引用与理由修订（代码逻辑零改动）。

---

## 模块结构

```
src/worker/runner.rs   [改] 两处文本：INTERVIEW_SYSTEM_PROMPT 决策 6 段 + L563-L570 收口审计跳过注释
```

---

## 核心定义

### 1. INTERVIEW_SYSTEM_PROMPT 决策 6（收敛段，现 L105-L108）

在「客户确认没有新内容后再出 status=wrap_up 收尾卡」后追加闸门说明：

```
…后再出 status=wrap_up 收尾卡。两判据任一不满足即回到常规出题。
wrap_up 出卡时工具会先自动跑完整性审计，未通过会返回缺口清单并拒绝出卡——
按清单用 requirement_write 补条目或继续出题卡消化缺口后重试；
收尾卡落库成功前不要向客户宣布访谈结束。
```

（ADR-018 决策 7 的「明确不做引擎审计」已被 ADR-020 推翻，提示词第 4 条七维提纲语义不变——提纲负责"问什么"，闸门负责"什么时候能收"。）

### 2. 收口审计跳过注释（现 L563-L570，逻辑不动）

物理替换旧理由（ADR-018 决策 7「审计是基线闭合仪式，访谈收敛不做闸门」已被推翻）：

```
// 跳过规则：① interview 模式跳过（ADR-020：interview 审计已前置为 wrap-up
// 出卡硬闸门——interview_question 工具内联触发，片段级短 run 收口处再跑一次
// 是成本/记录双爆炸，维持 ADR-018 的成本否决、推翻其闸门否决）；
// ② 本 run 已有 gate=AllClosed 的 active 审计（baseline_seal / wrap_up 工具
// 内联审计产物）时不再重复审计
```

`interview 模式整体跳过` 的 `tracing::debug!` 文案同步（"ADR-018 决策 7" → "ADR-020：审计已前置为 wrap-up 闸门"）。

---

## 调用关系

```
worker runner Start/Resume
  └─ build_session(mode=interview)
       └─ INTERVIEW_SYSTEM_PROMPT        ← 本步骤改：收敛引导补闸门
  └─ LoopOutcome::Completed（interview 分支）
       └─ 跳过收口审计（仅注释修订，逻辑不变）
```

---

## 设计要点

1. **只改文本不改逻辑**：run 收口审计的 interview 跳过分支是 ADR-020 决策 3 明确认可保留的（每 N run 常规审计被否决），行为零变化。
2. **注释引用跟着决策走**：旧注释把「审计是基线闭合仪式」当跳过理由，ADR-020 推翻的正是这句话——保留会误导后续维护者以为闸门不存在；成本否决理由仍然成立，分开表述。
3. **提示词引导只做"少撞闸"**：闸门的"不放过"由工具层保证（步骤 01），提示词负责让模型在尝试 wrap_up 前主动消化缺口，减少无效审计轮次（ADR-015 决策 7 过程引导哲学，interview 版）。
