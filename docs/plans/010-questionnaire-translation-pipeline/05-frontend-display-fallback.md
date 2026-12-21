# 步骤 5：前端 display 版呈现（fallback 原版）

> 文件：`frontend/src/types.ts`、`frontend/src/pages/ChatPage.tsx`、`frontend/src/components/AnsweredRoundCard.tsx`
> 依赖：[步骤 4](./04-gateway-answer-mapping.md)（DTO 出参）

---

## 目标

问卷面板与回显卡片的题面/选项/答案一律优先取 display 版，字段缺省（旧轮次、翻译回退轮）fallback 原版；旧数据零迁移即可用。

---

## 模块结构

```
frontend/src/
├── types.ts                        ← QuestionnaireItem 加 3 可选字段
├── pages/ChatPage.tsx              ← roundToAskCall 取 display 版
└── components/AnsweredRoundCard.tsx ← AnsweredItemCard 回显取 display 版
```

---

## 核心定义

```ts
// types.ts：
export interface QuestionnaireItem {
  // ...既有字段不动...
  /** 人话版题面（翻译者产物；缺省回退 question） */
  displayQuestion?: string
  /** 人话版选项（前缀下标与 options 对齐，末尾可含逃生选项） */
  displayOptions?: string[]
  /** 用户实际提交的答案文本（缺省回退 answer） */
  displayAnswer?: string
}

// ChatPage.tsx roundToAskCall：题面取人话版
questions: round.items.map((it) => ({
  questionId: it.questionKey,
  text: it.displayQuestion ?? it.question,
  options: it.displayOptions ?? it.options,
  multiSelect: it.multiSelect,
})),
// result 回显：answer: it.displayAnswer ?? it.answer ?? '（用户跳过）'

// AnsweredRoundCard.tsx AnsweredItemCard：
const shown = item.displayQuestion ?? item.question
const answerShown = item.displayAnswer ?? item.answer
```

---

## 调用关系

```
GET /questionnaires（DTO 已含 display 三字段）
  → roundToAskCall（收集轮作答：人话题面 + 人话选项 + 逃生选项）
  → AskUserCard 点选提交（提交文本 = 所见即所交，前端零映射逻辑）
  → AnsweredRoundCard（已提交轮回显：人话题面 + displayAnswer）
```

---

## 设计要点

1. 前端零映射逻辑：提交文本就是用户点选/输入的原文，下标映射全部在服务端（步骤 4）——前后端契约面最小
2. 所有取值用 `??` 兜底：旧轮次（display 全 NULL）与翻译回退轮自动呈现原版，前端不做版本判断
3. chat 流内 waiting 兜底挂起卡（数据源 suspendedCalls）保持专业版：它只是问卷面板不可用时的临时兜底，问卷面板（roundToAskCall）是人话呈现的唯一作答入口——两处题面来源不同是有意为之
4. 逃生选项「你帮我定」是 displayOptions 普通成员，AskUserCard 现有点选/自由输入交互自然覆盖，不新增组件逻辑
5. 遵守前端组件优先级红线：仅改数据映射不造新组件，AskUserCard / AnsweredRoundCard 复用现状
