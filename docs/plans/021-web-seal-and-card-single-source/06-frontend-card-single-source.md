# 步骤 06：前端——题卡 GET 单真源 + 未闭合卡「回复」按钮

> 文件：`frontend/src/api.ts`、`frontend/src/hooks/useInterviewQuestions.ts`、`frontend/src/components/InterviewQuestionsPanel.tsx`、`frontend/src/pages/ChatPage.tsx`
> 依赖：[步骤 03](./03-gateway-questions-single-source.md)（后端单真源 + 信号流就绪）

---

## 目标

题卡面板数据收敛为 GET 单真源（SSE 只触发重拉），未闭合 ask 卡加「回复」按钮预填对话输入框。

---

## 模块结构

```
frontend/src/
├── api.ts                                  [改] listQuestionCards 游标改 cardId；+sealBaseline 在步骤 07
├── hooks/useInterviewQuestions.ts          [重写]
├── components/InterviewQuestionsPanel.tsx  [改] +回复按钮
└── pages/ChatPage.tsx                      [改] 传 onReply
```

---

## 核心定义

```ts
// api.ts
/** 题卡历史（单真源，ADR-018 决策 5 单通道修订）：after = cardId 游标（严格小于） */
listQuestionCards(projectId: number, after?: number, limit?: number): Promise<QuestionCardDto[]>
// 事件流 URL 不变：questionsStreamUrl(projectId)

// useInterviewQuestions（重写后形态）
export function useInterviewQuestions(projectId: number | null): {
  cards: QuestionCardDto[]
  hasMore: boolean
  loadMore(): void
} {
  // 伪代码：
  // const load = useCallback(async (cursor?: number) => { GET 全量首页/翻页 → setCards },
  //                          [projectId])
  // useEffect(() => {
  //   if (projectId == null) return
  //   load()                                    // 初始拉取
  //   const es = new EventSource(questionsStreamUrl(projectId))
  //   es.onopen = () => load()                  // 重连兜底重拉
  //   es.addEventListener('question_cards_changed',
  //     () => load())                           // 信号重拉（数据只在 GET）
  //   return () => es.close()
  // }, [projectId])
  // loadMore：cardId 游标翻页（SSE 不再进列表，游标不错位，删除 sseArrivedRef 全套）
}

// InterviewQuestionsPanel.tsx
export default function InterviewQuestionsPanel({ projectId, onReply }: {
  projectId: number
  onReply(cardId: number): void
}) {
  // QuestionCardItem 增参：answered === false && status === 'ask' 时渲染
  // <Button variant="outline" size="sm" onClick={() => onReply(card.cardId)}>回复</Button>
  // 按钮放置：卡片操作区右下（与印章热区不冲突；wrap_up/listen 卡不渲染）
}

// ChatPage.tsx（interview 分支）
<InterviewQuestionsPanel
  projectId={props.selectedProjectId}
  onReply={(cardId) => setPromptPrefill(`对 访谈题卡 # ${cardId} 回应如下：`)}
/>
```

---

## 调用关系

```
SSE question_cards_changed / onopen ──触发──> GET listQuestionCards（唯一数据路径）
                                                      ↓ setCards
InterviewQuestionsPanel 渲染（未闭合 ask 卡带「回复」）
      ↓ 点击回复
onReply(cardId) → setPromptPrefill → PromptBar prefill（不自动发送）
      ↓ 用户补文案发送
user 消息进 run → agent 对照（cardId=N）摘要 → interview_answer 闭合 → 信号 → GET 刷新
```

---

## 设计要点

1. **删除合并逻辑而不是修它**：双通道错乱面在"合并"，重写为"信号→重拉"后 hook 里不再有任何两路数据源拼装；loadMore 游标错位防御（sseArrivedRef）随合并逻辑一起物理删除。
2. **预填文案与 agent 上下文对齐**：注入摘要格式为 `（cardId=N）main`（runner.rs interview_open_cards_digest），预填 `对 访谈题卡 # N 回应如下：` 模型可直接配对 interview_answer 闭合。
3. **不自动发送**：与"修改意见宏/定稿引导"既有预填约定一致，草稿权在用户。
4. **组件复用优先**：按钮用项目已有 coss Button（复用 RequirementsPage 操作按钮同款形态）；面板卡片结构不动。
