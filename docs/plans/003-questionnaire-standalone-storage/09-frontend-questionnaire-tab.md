# 步骤 09：前端问卷页签接入（呈现适配）

> 文件：`frontend/src/types.ts`、`frontend/src/api.ts`、`frontend/src/hooks/useProjectStream.ts`、`frontend/src/pages/ChatPage.tsx`、`frontend/src/components/AskUserCard.tsx`、`frontend/src/components/split-shell.tsx`
> 依赖：[步骤 05](./05-gateway-query-sse.md)、[步骤 06](./06-gateway-submit.md)；可与 07/08 并行
> 注：前端本期不入自检（ADR-008）；组件变更遵循 AGENTS.md 优先级——复用 AskUserCard 改造，不造新轮子

---

## 目标

所有问答卡片统一呈现在「问卷」页签（G5）：页签消费 GET + SSE 增量，提交走 submit 接口；聊天流移除 AskUserCard，改为轻量占位提示（Q6）。

---

## 模块结构

```
frontend/src/
├── types.ts                    [修改] QuestionnaireRound/Item、QuestionnaireUpdatedEvent 类型
├── api.ts                      [修改] fetchQuestionnaires / submitAnswers 封装
├── hooks/useProjectStream.ts   [修改] 监听 questionnaire_updated → dispatch
├── pages/ChatPage.tsx          [修改] 问卷页签数据流 + 聊天流占位
├── components/AskUserCard.tsx  [修改] 数据源从消息块改为问卷 DTO（复用渲染）
└── components/split-shell.tsx  [修改] 问卷页签从占位接真实内容
```

---

## 核心定义

```typescript
// types.ts（镜像 shared/schema/api.rs DTO，camelCase）
interface QuestionnaireProgress { answered: number; total: number }
interface QuestionnaireItem {
  id: number; questionKey: string; sortOrder: number; question: string;
  options?: string[]; multiSelect: boolean;
  answer?: string; answerText?: string;
  status: 'unanswered' | 'answered' | 'skipped';
  createdAt: number; answeredAt?: number;
}
interface QuestionnaireRound {
  id: number; runId: number; batch: number; turn?: number;
  summary?: string;
  status: 'collecting' | 'submitted' | 'superseded' | 'invalidated';
  progress: QuestionnaireProgress; items: QuestionnaireItem[];
  createdAt: number; submittedAt?: number;
}
interface QuestionnaireUpdatedEvent {
  roundId: number; status: QuestionnaireRound['status']; progress: QuestionnaireProgress;
}

// api.ts
function fetchQuestionnaires(projectId: number): Promise<QuestionnaireRound[]>
function submitAnswers(projectId: number, roundId: number,
  input: { answers: { questionKey: string; answer: string; skip?: boolean }[]; text?: string;
           provider?: string; model?: string }): Promise<SubmitAck>

// useProjectStream.ts
// STATE_EVENTS / 监听表追加 'questionnaire_updated'：
//   dispatch → 按 roundId 更新对应轮次（无则触发 fetchQuestionnaires 全量兜底）
```

数据流与交互：

```
进入页签 ─▶ fetchQuestionnaires（全量）
SSE questionnaire_updated ─▶ 按 roundId 更新 / 新轮次全量兜底
collecting 轮 ─▶ AskUserCard（items 驱动，multiSelect 多选渲染）
                └▶ 提交 ─▶ submitAnswers ─▶ 409/400 错误吐司展示缺失 key
submitted 轮 ─▶ 只读回显（答案 + answeredAt）
superseded/invalidated ─▶ 折叠/置灰（保留溯源可见）
聊天流 ─▶ agent_suspended 或存在 collecting 轮时渲染占位条
         "Agent 已发起问卷（x/y）→ 前往问卷页签"，点击切页签；不落库，纯前端状态
旧 answer 块消息（历史遗留）─▶ 聊天流降级为只读折叠卡片（不渲染作答交互）
```

---

## 调用关系

```
ChatPage ─ split-shell（问卷页签容器）
        ─ AskUserCard（题目卡片，props 从消息块视图模型换为 QuestionnaireItem[]）
        ─ useProjectStream（SSE 状态机）─▶ 问卷轮次 reducer
        ─ api.ts（REST）─▶ gateway /questionnaires、/submit
```

---

## 设计要点

1. **AskUserCard 复用改造**：渲染逻辑（选项按钮/多选/自由输入）保留，仅数据源由"消息块 result 解析"换为问卷 DTO——组件优先级第一顺位复用，不新建问卷组件。
2. **占位消息纯前端状态**（Q6 + G4）：聊天流占位基于 run_status(waiting) + 问卷事件本地渲染，后端消息表零写入；刷新后由页签数据重建。
3. **历史 answer 块降级渲染**：旧消息不回填问卷（Q5），聊天流内仍可见但只读，避免旧数据"复活"作答入口造成双通道提交。
4. **409/400 明示**：轮次已提交/作废（409）、缺题清单（400）直接吐司展示 key，用户可定位漏答题。
5. **提交后乐观不刷新**：提交成功不本地改状态，等 questionnaire_updated 事件回推（真源一致）；事件丢失靠页签重拉兜底。
