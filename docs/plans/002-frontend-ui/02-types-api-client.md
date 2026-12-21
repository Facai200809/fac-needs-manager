# 步骤 02：领域类型与 API client

> 文件：`frontend/src/types.ts` · `frontend/src/api.ts`
> 依赖：[步骤 01](./01-build-base.md)（构建可用）

---

## 目标

types.ts 与后端 DTO / ContentBlock / SSE payload 完全对齐；api.ts 封装全部 REST 端点（含 multipart 与 LLM 管理）。这是所有页面的数据基座。

## 模块结构

```
frontend/src/
├── types.ts   # 纯类型，零运行时
└── api.ts     # fetch 封装 + 端点函数，无 React 依赖
```

## 核心定义

```ts
// types.ts —— 镜像 src/shared/schema/api.rs（serde camelCase）
interface ProjectOut { id: number; name: string; description: string; createdAt: number; updatedAt: number }
interface ChatIn { content: string; provider?: string; model?: string }
interface ChatAck { projectId: number; jobId: number; jobKind: "start" | "resume" }  // 实际值小写，见 agent_run_job.rs as_str
interface ChatOut { id: number; role: "user" | "assistant" | "tool" | "system";
                    content: ContentBlock[]; runId: number | null; batch: number | null;
                    turn: number | null; createdAt: number }

// 镜像 src/shared/schema/chat.rs（tag="type"，变体 snake_case）
type ContentBlock =
  | { type: "text"; text: string }
  | { type: "reasoning"; reasoning: string }
  | { type: "tool_use"; id: string; name: string; input: unknown }
  | { type: "tool_result"; tool_use_id: string; content: string; is_error: boolean; suspended: boolean };

// 镜像 RequirementOut / RequirementDetail / RequirementSourceOut / ClarificationOut / BaselineOut
// 镜像 LlmProviderOut { apiKeySet: boolean } / LlmModelOut / LlmProviderIn / LlmModelIn

// SSE 事件 payload（镜像 runner.rs RunEvent 构造处 + sse.rs 回放段）
interface ChatMessageEvent  { id: number; role: string; content: ContentBlock[];
                              runId: number | null; batch: number | null; turn: number | null; createdAt: number }
interface RunStatusEvent    { runId: number; status: string; batch: number; turn: number;
                              state: { suspendedCalls?: SuspendedCall[] } | null }
interface RunStartedEvent   { runId: number; batch: number }
interface AgentDeltaEvent   { text: string }
type AgentSuspendedEvent = SuspendedCall[];          // payload 就是数组
interface RunFinishedEvent  { status: "completed" | "budget_exhausted"; summary?: string;
                              turns?: number; costCny?: number }
interface RunFailedEvent    { error: string }

// 镜像 run.state.suspendedCalls + ask_user.rs args schema
interface SuspendedCall { toolUseId: string; toolName: string;
                          args: { questions: { text: string; options?: string[] }[] } }

// api.ts —— fetch 封装
async function request<T>(path: string, init?: RequestInit): Promise<T>   // 非 2xx 抛 Error(message)

export const api = {
  listProjects(): Promise<ProjectOut[]>,                 // GET /api/projects
  createProject(form: { name; description; attachments: File[] }): Promise<ProjectOut>,  // multipart POST
  getProject(id): Promise<ProjectOut>,
  sendChat(projectId, input: ChatIn): Promise<ChatAck>,  // 202 也算成功
  listChat(projectId): Promise<ChatOut[]>,
  listRequirements(projectId): Promise<RequirementOut[]>,
  getRequirement(projectId, rid): Promise<RequirementDetail>,
  listBaselines(projectId): Promise<BaselineOut[]>,
  getBaseline(projectId, bid): Promise<BaselineOut>,
  listProviders(): Promise<LlmProviderOut[]>,
  createProvider(input: LlmProviderIn): Promise<LlmProviderOut>,
  deleteProvider(name): Promise<void>,
  listModels(): Promise<LlmModelOut[]>,
  createModel(input: LlmModelIn): Promise<LlmModelOut>,
  deleteModel(name): Promise<void>,
}
export const streamUrl = (projectId: number) => `/api/projects/${projectId}/stream`;
```

## 调用关系

```
pages / hooks ──► api.*（REST）          api ──► /api/**（vite 代理 → gateway:8080）
pages / hooks ──► types（ContentBlock / DTO / SSE payload）
SSE 不走 api.ts：EventSource 直连 streamUrl（原生协议，fetch 封装不适用）
```

## 设计要点

1. **DTO 手工镜像而非代码生成**：后端 DTO 面积小（<15 个），手工镜像成本低于维护生成链路；对齐依据是 api.rs 的 serde 标注，字段漂移靠 tsc + 实测暴露
2. **ContentBlock 保留后端 snake_case 变体名**（tool_use / tool_use_id）：这是落库 JSON 的原样透出，前端不转义，避免双份命名
3. **202 视为成功**：sendChat 返回 ChatAck，request 只按 HTTP 层判定，不特判 202
4. **multipart 手拼 FormData**：attachments 数组逐个 append，字段名与 gateway 解析端对齐（name / description / attachments[]）
5. **SSE payload 类型单独定义**：事件 payload 与 REST DTO 结构相近但不同（如 ChatMessageEvent 无 createdAt 差异、AgentSuspendedEvent 是裸数组），分开镜像防止误复用
