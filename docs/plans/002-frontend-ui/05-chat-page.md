# 步骤 05：对话页组装

> 文件：`frontend/src/pages/ChatPage.tsx`
> 依赖：[步骤 03](./03-sse-hook.md)（useProjectStream）· [步骤 04](./04-message-blocks.md)（MessageBlocks）· [步骤 06](./06-suspend-card.md)（SuspendCard）

---

## 目标

对话页全量组装：项目侧栏 + 消息流 + 流式气泡 + 输入发送 + 挂起卡片 + run 状态条。这是四页核心。

## 模块结构

```
frontend/src/pages/
└── ChatPage.tsx   # 接收 App 下发的 selectedProjectId / onSelectProject
```

## 核心定义

```tsx
interface ChatPageProps {
  selectedProjectId: number | null;
  onSelectProject(id: number): void;
  onGoProjects(): void;               // 跳项目管理页（App 切页）
}

function ChatPage(props): ReactElement {
  const { state, appendLocalUserMessage, clearSuspend } = useProjectStream(props.selectedProjectId);
  // 布局（伪代码）：
  // 左侧栏：项目列表（api.listProjects，name + id），点击 → onSelectProject；
  //         选中项高亮；入口按钮 → onGoProjects（切到项目管理页做完整创建/传附件）
  // 右侧主区（selectedProjectId 为空时显示引导空态）：
  //   顶部状态条：runStatus 徽标（running 转 spinner / waiting 黄 / failed 红 / idle 灰）+ SSE 连接状态
  //   消息流：state.messages 逐条渲染——user 右侧气泡、assistant 左侧气泡内嵌 MessageBlocks
  //           streamingText 非空 → 追加"流式气泡"（打字机尾部光标）
  //           suspendedCalls 非空 → 消息流尾部插入 SuspendCard
  //   输入区：textarea + 发送按钮（Enter 发送，Shift+Enter 换行）；
  //           可选 provider/model 下拉（api.listProviders/listModels，留空走默认）
  async function handleSend(content: string) {
    await api.sendChat(projectId, { content, provider?, model? });
    appendLocalUserMessage(content);
    clearSuspend();   // 答复场景：立即收起卡片，Resume 流程由 SSE 事件接续呈现
  }
}
```

## 调用关系

```
App(selectedProjectId) ──► ChatPage ──► useProjectStream（SSE 状态）
                              ├──► api.listProjects / sendChat / listProviders / listModels
                              ├──► MessageBlocks（每条 assistant 消息）
                              └──► SuspendCard ──► handleSend（答复文本即 chat content）
```

## 设计要点

1. **答复就是发消息**：后端 chat 判定规则（run waiting → Resume）对前端透明，前端不区分"发消息"与"答复"，统一走 handleSend——协议理解成本最小
2. **流式气泡独立于消息流**：streamingText 在消息流尾部以进行中样式渲染，run_started 清空、run_finished 落定，不与落定消息混排
3. **provider/model 选择可选留空**：默认走服务端配置；下拉只在调试会话级 LLM 切换时用，属高级选项（折叠进输入区角落）
4. **消息流自动滚底**：新消息 / delta 到达时滚动到底部，用户上滚则暂停自动滚动（读历史不被打扰）
5. **空态引导**：无选中项目 / 无消息各有空态文案，避免空白主区
6. **参考组件对照（README 约定）**：输入区先评估 devl 的 `prompt-bar`；流式气泡先评估 `streamed-reply`（接 streamingText）；含来源引用的答复评估 `footnoted-answer`。适用则 `npx shadcn@latest add <url>` 安装改造，不适用记录理由
