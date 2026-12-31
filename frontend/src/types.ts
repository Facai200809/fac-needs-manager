//! 领域类型：手工镜像后端 DTO（serde camelCase）与 SSE payload
//!
//! - DTO 对齐 `src/shared/schema/api.rs`（camelCase）
//! - ContentBlock 对齐 `src/shared/schema/chat.rs`（tag = "type"，变体 snake_case 原样透出）
//! - SSE 事件对齐 `src/worker/runner.rs` RunEvent payload 与 `src/gateway/sse.rs` 回放段
//! 字段漂移靠 tsc + 浏览器实测暴露，不引入代码生成链路。

// ── REST DTO（镜像 api.rs）──

/** 项目出参 */
export interface ProjectOut {
  id: number
  name: string
  description: string
  /** 管线模式（ADR-018）：questionnaire / interview */
  mode: 'questionnaire' | 'interview'
  createdAt: number
  updatedAt: number
}

/** 项目编辑入参（name 去首尾空白后必填） */
export interface ProjectUpdateIn {
  name: string
  description: string
}

/** 发送对话入参（provider/model 可选，缺省走服务端默认）。
 *  答卷不再走本接口：结构化答复统一走问卷 submit 接口（ADR-009） */
export interface ChatIn {
  content: string
  provider?: string
  model?: string
}

/** 发送对话应答（202 已入队；jobKind 实际值小写 start/resume） */
export interface ChatAck {
  projectId: number
  jobId: number
  jobKind: 'start' | 'resume'
}

/** 消息出参（content 为 ContentBlock 数组原样透出） */
export interface ChatOut {
  id: number
  role: 'user' | 'assistant' | 'tool' | 'system'
  content: ContentBlock[]
  runId: number | null
  batch: number | null
  turn: number | null
  createdAt: number
}

/** 需求条目状态（ADR-004 修订三态；baselined 为无出边终态） */
export type RequirementStatus = 'drafted' | 'confirmed' | 'baselined'

/** 需求条目出参（看板） */
export interface RequirementOut {
  id: number
  projectId: number
  title: string
  story: string
  /** 验收标准 JSON 数组（Agent 产出，形状可能漂移） */
  acceptanceCriteria: unknown
  status: RequirementStatus
  version: number
  /** 条目归属基线（物化模型：判断"此行属于哪个周期"） */
  baselineId: number
  /** 跨周期同一性（首行 = 自身 id，副本继承） */
  originId: number
  createdAt: number
  updatedAt: number
}

/** 追溯来源出参 */
export interface RequirementSourceOut {
  id: number
  kind: string
  refId: number
  quote: string | null
  createdAt: number
}

/** 澄清问答出参 */
export interface ClarificationOut {
  id: number
  question: string
  options: unknown
  answer: string | null
  status: string
  createdAt: number
  answeredAt: number | null
}

/** 需求详情出参（requirement 字段经 serde(flatten) 摊平进本结构） */
export interface RequirementDetail extends RequirementOut {
  sources: RequirementSourceOut[]
  clarifications: ClarificationOut[]
}

/** 基线快照出参 */
export interface BaselineOut {
  id: number
  projectId: number
  versionNo: number
  /** open | sealed（产品原型页据此只留 sealed 基线） */
  status: string
  snapshot: unknown
  diffFrom: unknown
  createdAt: number
}

// ── LLM 资源管理（api.rs LlmProviderIn/Out · LlmModelIn/Out）──

/** provider 登记入参（apiKey 与 apiKeyEnv 二选一，env 优先） */
/**
 * LLM 适配器枚举：与 genai 0.6 AdapterKind 预设一一对齐（lower-str）。
 * openai / anthropic / ollama 为"通用协议"适配器，登记时必填 baseUrl；
 * 其余预设 genai 内置默认 endpoint，baseUrl 可留空
 * （zai 预设模型名 `zai_coding::glm-4.6` 自动路由智谱 coding plan endpoint）。
 */
export type LlmAdapter =
  | 'openai'
  | 'openai_resp'
  | 'gemini'
  | 'anthropic'
  | 'fireworks'
  | 'together'
  | 'groq'
  | 'aihubmix'
  | 'mimo'
  | 'moonshot'
  | 'nebius'
  | 'xai'
  | 'deepseek'
  | 'zai'
  | 'bigmodel'
  | 'aliyun'
  | 'baidu'
  | 'cohere'
  | 'ollama'
  | 'ollama_cloud'
  | 'vertex'
  | 'github_copilot'
  | 'opencode_go'
  | 'bedrock_api'
  | 'open_router'
  | 'minimax'

/** 通用协议适配器：唯一要求填 baseUrl 的三个预设（与后端 requires_base_url 对齐） */
export const ADAPTERS_NEED_BASE_URL: readonly LlmAdapter[] = [
  'openai',
  'anthropic',
  'ollama',
]

export interface LlmProviderIn {
  name: string
  adapter: LlmAdapter
  baseUrl: string
  apiKey?: string
  apiKeyEnv?: string
}

/** provider 出参（api-key 脱敏为 apiKeySet 布尔） */
export interface LlmProviderOut {
  id: number
  name: string
  adapter: LlmAdapter
  baseUrl: string
  apiKeySet: boolean
  enabled: boolean
  createdAt: number
  updatedAt: number
}

/** model 登记入参（provider 为逻辑名；isDefault 置真时后端清零其他默认） */
export interface LlmModelIn {
  name: string
  provider: string
  isDefault?: boolean
}

/** model 出参 */
export interface LlmModelOut {
  id: number
  name: string
  provider: string
  providerId: number
  isDefault: boolean
  enabled: boolean
  createdAt: number
  updatedAt: number
}

/** provider 编辑入参（name 不可改；apiKey/apiKeyEnv 缺省保持、空串清除） */
export interface LlmProviderUpdateIn {
  adapter: LlmAdapter
  baseUrl: string
  apiKey?: string
  apiKeyEnv?: string
}

/** model 编辑入参（改名 / 换 provider / 设默认） */
export interface LlmModelUpdateIn {
  name: string
  provider: string
  isDefault?: boolean
}

/** 可用模型探测入参（key 来源 env > 明文 > 已登记 provider 库内 key） */
export interface ProbeModelsIn {
  adapter: LlmAdapter
  baseUrl: string
  apiKey?: string
  apiKeyEnv?: string
  provider?: string
}

/** 可用模型探测出参 */
export interface ProbeModelsOut {
  models: string[]
}

/** ask_user 结构化答复项（answer 块元素，历史遗留消息只读渲染用） */
export interface AnswerItem {
  questionId: string
  answer: string
}

// ── 问卷（镜像 api.rs 问卷 DTO，ADR-009）──

/** 问卷进度（answered 口径 = answered + skipped） */
export interface QuestionnaireProgress {
  answered: number
  total: number
}

/** 问卷题目出参 */
export interface QuestionnaireItem {
  id: number
  questionKey: string
  sortOrder: number
  question: string
  options?: string[]
  multiSelect: boolean
  answer?: string
  answerText?: string
  /** 人话版题面（翻译者产物；缺省回退 question） */
  displayQuestion?: string
  /** 人话版选项（前缀下标与 options 对齐，末尾可含逃生选项） */
  displayOptions?: string[]
  /** 用户实际提交的答案文本（缺省回退 answer） */
  displayAnswer?: string
  status: 'unanswered' | 'answered' | 'skipped'
  createdAt: number
  answeredAt?: number
}

/** 问卷轮次出参 */
export interface QuestionnaireRound {
  id: number
  runId: number
  batch: number
  turn?: number
  summary?: string
  status: 'collecting' | 'submitted' | 'superseded' | 'invalidated'
  progress: QuestionnaireProgress
  items: QuestionnaireItem[]
  createdAt: number
  submittedAt?: number
}

/** 提交答卷入参 */
export interface SubmitAnswersIn {
  answers: { questionKey: string; answer: string; skip?: boolean }[]
  text?: string
  provider?: string
  model?: string
}

/** 提交答卷应答（202 已受理并入队 Resume） */
export interface SubmitAck {
  roundId: number
  jobId: number
  jobKind: string
}

/** questionnaire_updated 事件 payload */
export interface QuestionnaireUpdatedEvent {
  roundId: number
  status: QuestionnaireRound['status']
  progress: QuestionnaireProgress
}

// ── 访谈题卡（ADR-018，镜像 api.rs QuestionCardDto）──

/** 题卡出参（GET 单真源 + 信号事件共用结构，ADR-018 决策 5 单通道修订；answered 为表内真实状态） */
export interface QuestionCardDto {
  /** 题卡 tool_result 消息 id（兼容保留；表行未回填时 = 0） */
  messageId: number
  /** 题卡表行 id（分页 after 游标锚点、闭合引用锚点、渲染 key） */
  cardId: number
  /** 卡片原始状态：ask=照读主问题 / listen=暂无新问题 / wrap_up=收敛结束卡 / answered=已闭合 */
  status: 'ask' | 'listen' | 'wrap_up' | 'answered'
  /** status == "answered"（表内真实状态读取，非读侧推导；wrap_up 卡恒 false） */
  answered: boolean
  /** 照读主问题（listen 态为空串） */
  main: string
  /** 备用问法（≤2） */
  followUps: string[]
  /** 答案摘要（interview_answer 闭合时写入；未闭合不返回） */
  answerSummary?: string
  createdAt: number
}

// ── 产物（ADR-012 去版本化归属基线，镜像 api.rs ArtifactOut）──

/** 产物出参（版本展示 = baselineVersionNo 联查，产物自身无版本语义） */
export interface ArtifactItem {
  id: number
  baselineId: number
  baselineVersionNo: number
  /** 类型存储串：srs / prd / user_story / use_case_set / acceptance / prototype */
  artifactType: string
  /** 中文类型名 */
  typeLabel: string
  /** 人读展示名（预览卡片标题） */
  fileName: string
  /** workspace 内相对路径（机器真源） */
  relativePath: string
  createdAt: number
  updatedAt: number
}

/** artifact_updated 事件 payload（action: registered=新登记 / overwritten=覆盖） */
export interface ArtifactUpdatedEvent {
  artifactId: number
  artifactType: string
  typeLabel: string
  baselineId: number
  versionNo: number
  fileName: string
  relativePath: string
  updatedAt: number
  action: 'registered' | 'overwritten'
}

/** requirement_updated 事件 payload（用户确认/回退/废弃动作，ADR-004 修订） */
export interface RequirementUpdatedEvent {
  requirementId: number
  originId: number
  status: RequirementStatus
  version: number
  baselineId: number
}

/** seal_blocked 事件 payload（seal 事务 UnconfirmedItems 拒绝，确认权在人）：驱动对话页前往确认提示卡 */
export interface SealBlockedEvent {
  unconfirmedCount: number
}

/** 定稿阻断展示态（REST 推导真源，GET /baselines/seal-blocked）：刷新/重连后重建提示卡 */
export interface SealBlockedStatus {
  blocked: boolean
  gapCount: number
  unconfirmedCount: number
}

// ── ContentBlock（镜像 chat.rs，tag="type"，变体 snake_case 原样透出）──

export type ContentBlock =
  | { type: 'text'; text: string }
  | { type: 'reasoning'; reasoning: string }
  | { type: 'tool_use'; id: string; name: string; input: unknown }
  | {
      type: 'tool_result'
      tool_use_id: string
      content: string
      is_error: boolean
      suspended: boolean
    }
  | { type: 'answer'; answers: AnswerItem[]; text: string }

// ── SSE 事件 payload（与 REST DTO 结构相近但不同，单独定义防误复用）──

/** ask_user 挂起调用（run.state.suspendedCalls 数组元素） */
export interface SuspendedCall {
  toolUseId: string
  toolName: string
  args: { questions: { question_id?: string; text: string; options?: string[] }[] }
}

/** chat_message 事件（回放 + 落库消息推送） */
export interface ChatMessageEvent {
  id: number
  role: string
  content: ContentBlock[]
  runId: number | null
  batch: number | null
  turn: number | null
  createdAt: number
}

/** run_status 事件（回放最新 run 状态；PgListener 失败时仅有 status 字段） */
export interface RunStatusEvent {
  runId?: number
  status: string
  batch?: number
  turn?: number
  state: { suspendedCalls?: SuspendedCall[] } | null
  /** status=failed 时的原始上游报错（落库于 run.summary，刷新后可还原） */
  error?: string | null
}

/** run_started 事件 */
export interface RunStartedEvent {
  runId: number
  batch: number
}

/** agent_delta 事件（按块分型：text/reasoning 文本增量 + tool 即时通知；batch=0 为原型系统管线过程流） */
export type AgentDeltaEvent =
  | { kind: 'text'; text: string; batch?: number }
  | { kind: 'reasoning'; text: string; batch?: number }
  | { kind: 'tool'; name: string; batch?: number }

/** agent_suspended 事件：payload 就是 SuspendedCall 裸数组 */
export type AgentSuspendedEvent = SuspendedCall[]

/** run_finished 事件（batch=0 为原型等系统管线 run，对话页忽略） */
export interface RunFinishedEvent {
  status: 'completed' | 'budget_exhausted'
  summary?: string
  turns?: number
  costCny?: number
  runId?: number
  batch?: number
}

/** run_failed 事件 */
export interface RunFailedEvent {
  error: string
  runId?: number
  batch?: number
}

// ── 产品原型（ADR-021）──

/** POST /prototype 入参（instruction 为迭代占位，v1 恒不传） */
export interface PrototypeGenerateIn {
  baselineId?: number
  instruction?: string
}

/** 202 受理响应 */
export interface PrototypeGenerateAck {
  jobId: number
  baselineId: number
}
