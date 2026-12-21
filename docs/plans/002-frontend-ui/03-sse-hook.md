# 步骤 03：SSE hook（useProjectStream）

> 文件：`frontend/src/hooks/useProjectStream.ts`
> 依赖：[步骤 02](./02-types-api-client.md)（SSE payload 类型）

---

## 目标

把 `/api/projects/{id}/stream` 的七种事件收敛为一个对话状态机：消息列表、流式气泡、run 状态、挂起调用。对话页只消费 hook 返回值，不接触 EventSource。

## 模块结构

```
frontend/src/hooks/
└── useProjectStream.ts   # 唯一 SSE 入口，useReducer 管理状态
```

## 核心定义

```ts
interface StreamState {
  messages: ChatMsg[];            // 落定消息（回放 + run_finished 落定的本地 summary）
  streamingText: string | null;   // agent_delta 聚合中的助手气泡（null = 无进行中 run 输出）
  runStatus: "idle" | "running" | "waiting" | "failed" | "completed" | "budget_exhausted";
  suspendedCalls: SuspendedCall[];// 非空时对话页渲染挂起卡片
  connected: boolean;             // EventSource onopen/onerror
}
interface ChatMsg { key: string; msg: ChatOut }   // key：消息 id，本地落定消息用 "local-N"

function useProjectStream(projectId: number | null): {
  state: StreamState;
  appendLocalUserMessage(content: string): void;   // sendChat 成功后乐观追加（后端已落库，刷新即回放）
  clearSuspend(): void;                            // 答复提交后立即收起挂起卡片（不等 run_started）
}
```

事件处理（reducer 分支伪代码）：

```
// 监听方式（阻断级要点）：后端是命名事件（event: chat_message 等），
// 命名事件不触发 onmessage，必须对每种事件 addEventListener：
// ["chat_message","run_status","run_started","agent_delta",
//  "agent_suspended","run_finished","run_failed"].forEach(name =>
//   es.addEventListener(name, e => dispatch(parse(name, e))))

chat_message   → messages 按 id 去重追加（EventSource 重连时后端按 Last-Event-ID 补拉，仍需防御重复）
run_status     → status=waiting 且 state.suspendedCalls 非空 → suspendedCalls + runStatus=waiting
                 status=running → runStatus=running
                 未知 status（如 PgListener 失败的 listen_unavailable）→ 容错：不动 runStatus，仅记录
run_started    → 清 streamingText / suspendedCalls；runStatus=running
agent_delta    → streamingText += payload.text
agent_suspended→ suspendedCalls = payload（裸数组）；runStatus=waiting
run_finished   → status=completed：summary 落定为本地助手消息（key="local-N"），清 streamingText/suspendedCalls
                 status=budget_exhausted：同上 + runStatus=budget_exhausted
run_failed     → runStatus=failed，error 经 state 暴露（对话页展示错误条）
```

## 调用关系

```
ChatPage ──► useProjectStream(projectId)
                ├──► new EventSource(streamUrl(projectId))    // 原生 SSE，浏览器自动带 Last-Event-ID 重连
                ├──► 逐事件 addEventListener（命名事件）分发 reducer
                └──► projectId 变化 → 关旧连接、清状态、重连
```

## 设计要点

1. **run_finished 的 summary 落定为本地消息**：后端实时流不推 chat_message（落库消息只在回放时出现），不落定则完成瞬间消息会"消失"；本地消息 key 用 `local-N`，与后续回放的正式消息按"assistant + 文本相同"去重，避免刷新/重连后出现两条
2. **乐观用户消息同样需要去重**：appendLocalUserMessage 后断线重连时，补拉（id > Last-Event-ID）会把已落库的用户消息拉回来——回放消息按"role=user + content 文本相同"与本地乐观消息去重，规则与上一条对称
3. **命名事件监听**：后端 SSE 事件带 event 名，必须逐事件 addEventListener（见 reducer 伪代码头部），onmessage 只收无名事件——此处写错会导致实时事件全部静默丢失
4. **不手工管理 Last-Event-ID**：EventSource 断线自动重连并携带最后收到的 Event-ID，后端 sse.rs 按消息 id 补拉——前端只做去重防御
5. **projectId=null 时保持 idle**：App 壳的选中项目可为空，hook 必须容忍
6. **delta 不逐字渲染系统消息**：streamingText 单独成气泡，run_finished 落定后合并进消息流，避免"流式气泡 + 落定消息"双份
7. **useReducer 而非多 useState**：七种事件对同一状态集做原子更新，reducer 保证一次事件一次渲染
