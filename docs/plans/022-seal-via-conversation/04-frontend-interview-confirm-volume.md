# 步骤 04：interview 模式右栏问卷/确认卷渲染路径

> 文件：`frontend/src/pages/ChatPage.tsx`
> 依赖：[步骤 03](./03-interview-mode-seal-tools.md)（挂载后 ask_user 才会在 interview run 中出卷）

---

## 目标

interview 模式对话页右栏当前只渲染题卡面板（`asksContent` 按 mode 分支，interview → `InterviewQuestionsPanel`），ask_user 出的定稿确认卷/问卷轮在该模式下无渲染路径。补齐：interview 模式右栏提供问卷页签（复用 questionnaire 模式既有问卷组件）。

---

## 模块结构

```
frontend/src/pages/ChatPage.tsx
└── asksContent (useMemo)   [改] interview 分支从"单题卡面板"改为"题卡 + 问卷"复合视图
```

---

## 核心定义

```tsx
// asksContent interview 分支（伪代码，具体布局编码时按现有页签组件结构落地）：
//   interview 模式：
//     - 若项目存在 questionnaire_round（收集中轮或已提交轮）→ 渲染问卷页签组件
//       （复用 questionnaire 模式 asksContent 的问卷组件，组件不改）
//     - 无问卷轮 → 维持 InterviewQuestionsPanel 单视图（确认卷出现前不打扰）
//     - 确认卷属问卷轮（purpose=baseline_seal 落 questionnaire_round），同一渲染路径覆盖
```

组件复用优先级（AGENTS.md 红线）：questionnaire 模式的问卷页签组件直接复用，不改其内部；仅 ChatPage 的 asksContent 分支调整组合方式。

---

## 调用关系

```
ask_user 出卷（interview run）→ questionnaire_round 落库 → SSE questionnaire_updated
        → ChatPage asksContent → interview 分支渲染问卷组件 → 用户确认提交
        → run 恢复 → 模型调 baseline_seal（步骤 03 链路）
```

---

## 设计要点

1. **复用不造轮子**：问卷组件（含翻译后题面、印章、已答筛选）原样复用；interview 模式只解决"可见性"。
2. **默认不打扰**：无问卷轮时 interview 右栏保持纯题卡视图（现场访谈场景问卷是低频动作，定稿确认卷只在收口期出现）。
3. **自动重挂起兼容**：既有"batch 完成后未完成问卷自动切回 waiting + 前端提示卡"机制对 interview run 同样生效，无需改动。
4. 验收：interview 项目中 ask_user 出确认卷 → 右栏可见 → 提交后模型继续 run。
