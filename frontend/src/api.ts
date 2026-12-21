//! REST client：fetch 封装 + 全部端点函数（含 multipart 与 LLM 管理）
//!
//! 无 React 依赖；SSE 不走本模块（EventSource 直连 streamUrl，见 useProjectStream）。
//! 端点行为以 spec/api-contract.md 为准。

import type {
  ArtifactItem,
  BaselineOut,
  ChatAck,
  ChatIn,
  ChatOut,
  LlmModelIn,
  LlmModelOut,
  LlmModelUpdateIn,
  LlmProviderIn,
  LlmProviderOut,
  LlmProviderUpdateIn,
  ProbeModelsIn,
  ProbeModelsOut,
  ProjectOut,
  ProjectUpdateIn,
  PrototypeGenerateAck,
  PrototypeGenerateIn,
  QuestionCardDto,
  QuestionnaireRound,
  RequirementDetail,
  RequirementOut,
  SealBlockedStatus,
  SubmitAck,
  SubmitAnswersIn,
} from './types'

/** 非 2xx 抛 Error(message)（后端错误体是纯文本）；202 已入队也算成功 */
async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, init)
  if (!res.ok) {
    const text = await res.text()
    throw new Error(text || `请求失败（HTTP ${res.status}）`)
  }
  if (res.status === 204) {
    return undefined as T
  }
  return (await res.json()) as T
}

function jsonInit(method: string, body: unknown): RequestInit {
  return {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  }
}

export const api = {
  // ── 项目 ──
  listProjects(): Promise<ProjectOut[]> {
    return request('/api/projects')
  },
  /** multipart 创建项目：字段名与 gateway 解析端对齐（name / description / attachments） */
  createProject(form: {
    name: string
    description: string
    attachments: File[]
  }): Promise<ProjectOut> {
    const fd = new FormData()
    fd.append('name', form.name)
    if (form.description) {
      fd.append('description', form.description)
    }
    // 浏览器自动设 multipart boundary，不手写 Content-Type
    for (const file of form.attachments) {
      fd.append('attachments', file)
    }
    return request('/api/projects', { method: 'POST', body: fd })
  },
  getProject(id: number): Promise<ProjectOut> {
    return request(`/api/projects/${id}`)
  },
  updateProject(id: number, input: ProjectUpdateIn): Promise<ProjectOut> {
    return request(`/api/projects/${id}`, jsonInit('PUT', input))
  },
  deleteProject(id: number): Promise<void> {
    return request(`/api/projects/${id}`, { method: 'DELETE' })
  },

  // ── 对话 ──
  sendChat(projectId: number, input: ChatIn): Promise<ChatAck> {
    return request(`/api/projects/${projectId}/chat`, jsonInit('POST', input))
  },
  listChat(projectId: number): Promise<ChatOut[]> {
    return request(`/api/projects/${projectId}/chat`)
  },

  // ── 问卷（ADR-009：答卷唯一通道）──
  fetchQuestionnaires(projectId: number): Promise<QuestionnaireRound[]> {
    return request(`/api/projects/${projectId}/questionnaires`)
  },
  submitAnswers(
    projectId: number,
    roundId: number,
    input: SubmitAnswersIn,
  ): Promise<SubmitAck> {
    return request(
      `/api/projects/${projectId}/questionnaires/${roundId}/submit`,
      jsonInit('POST', input),
    )
  },

  // ── 需求 / 基线 ──
  /** 需求条目列表：view 缺省 active（看板三列）；retired = 已废弃筛选；
   *  baselineId 可选 = 服务端按指定基线过滤（看板切基线），缺省 active scope */
  listRequirements(
    projectId: number,
    view?: 'active' | 'retired',
    baselineId?: number,
  ): Promise<RequirementOut[]> {
    const params = new URLSearchParams()
    if (view) params.set('view', view)
    if (baselineId != null) params.set('baselineId', String(baselineId))
    const qs = params.toString()
    return request(`/api/projects/${projectId}/requirements${qs ? `?${qs}` : ''}`)
  },
  getRequirement(projectId: number, rid: number): Promise<RequirementDetail> {
    return request(`/api/projects/${projectId}/requirements/${rid}`)
  },
  /** 用户确认条目（幂等：已确认原样返回 200） */
  confirmRequirement(projectId: number, rid: number): Promise<RequirementOut> {
    return request(`/api/projects/${projectId}/requirements/${rid}/confirm`, {
      method: 'POST',
    })
  },
  /** 用户回退待确认（confirmed → drafted，version+1） */
  rollbackRequirement(projectId: number, rid: number): Promise<RequirementOut> {
    return request(`/api/projects/${projectId}/requirements/${rid}/rollback`, {
      method: 'POST',
    })
  },
  /** 用户废弃（rationale 必填；软删 + 变更登记） */
  retireRequirement(
    projectId: number,
    rid: number,
    rationale: string,
  ): Promise<RequirementOut> {
    return request(
      `/api/projects/${projectId}/requirements/${rid}/retire`,
      jsonInit('POST', { rationale }),
    )
  },
  listBaselines(projectId: number): Promise<BaselineOut[]> {
    return request(`/api/projects/${projectId}/baselines`)
  },
  /** 活跃基线（open）：无 open 基线时 204 → undefined（动作置灰判定数据源） */
  listBaselinesActive(projectId: number): Promise<BaselineOut | undefined> {
    return request(`/api/projects/${projectId}/baselines/active`)
  },
  getBaseline(projectId: number, bid: number): Promise<BaselineOut> {
    return request(`/api/projects/${projectId}/baselines/${bid}`)
  },
  /** 定稿阻断展示态（ADR-015 修订）：刷新/重连后重建"定稿被拦下"提示卡的推导真源 */
  fetchSealBlocked(projectId: number): Promise<SealBlockedStatus> {
    return request(`/api/projects/${projectId}/baselines/seal-blocked`)
  },

  // ── 产物（ADR-012：列表 + 预览文件流）──
  listArtifacts(projectId: number): Promise<ArtifactItem[]> {
    return request(`/api/projects/${projectId}/artifacts`)
  },
  /** 预览文件流地址（EventSource 之外的二进制流，直接给 fetch / iframe / a[href]） */
  artifactFileUrl(projectId: number, artifactId: number): string {
    return `/api/projects/${projectId}/artifacts/${artifactId}/file`
  },

  // ── 产品原型（ADR-021：触发生成 + 目录级预览）──
  generatePrototype(
    projectId: number,
    input: PrototypeGenerateIn = {},
  ): Promise<PrototypeGenerateAck> {
    return request(`/api/projects/${projectId}/prototype`, jsonInit('POST', input))
  },
  /** 原型目录级静态预览地址（iframe 直嵌；path 缺省 index.html 入口） */
  prototypePreviewUrl(projectId: number, artifactId: number, path = 'index.html'): string {
    return `/api/projects/${projectId}/artifacts/${artifactId}/preview/${path}`
  },

  // ── LLM 资源管理 ──
  listProviders(): Promise<LlmProviderOut[]> {
    return request('/api/llm/providers')
  },
  createProvider(input: LlmProviderIn): Promise<LlmProviderOut> {
    return request('/api/llm/providers', jsonInit('POST', input))
  },
  updateProvider(
    name: string,
    input: LlmProviderUpdateIn,
  ): Promise<LlmProviderOut> {
    return request(`/api/llm/providers/${encodeURIComponent(name)}`, jsonInit('PUT', input))
  },
  deleteProvider(name: string): Promise<void> {
    return request(`/api/llm/providers/${encodeURIComponent(name)}`, {
      method: 'DELETE',
    })
  },
  listModels(): Promise<LlmModelOut[]> {
    return request('/api/llm/models')
  },
  createModel(input: LlmModelIn): Promise<LlmModelOut> {
    return request('/api/llm/models', jsonInit('POST', input))
  },
  updateModel(name: string, input: LlmModelUpdateIn): Promise<LlmModelOut> {
    return request(`/api/llm/models/${encodeURIComponent(name)}`, jsonInit('PUT', input))
  },
  deleteModel(name: string): Promise<void> {
    return request(`/api/llm/models/${encodeURIComponent(name)}`, {
      method: 'DELETE',
    })
  },
  // ── 访谈题卡（ADR-018 决策 5 单通道修订：GET 单真源 + 信号 SSE，web 侧免 token 同源访问）──
  /** 题卡历史倒序分页（单真源）：after=cardId 游标（严格小于），缺省拉最新一页 */
  listQuestionCards(projectId: number, after?: number, limit?: number): Promise<QuestionCardDto[]> {
    const params = new URLSearchParams()
    if (after != null) params.set('after', String(after))
    if (limit != null) params.set('limit', String(limit))
    const qs = params.toString()
    return request(`/api/projects/${projectId}/interview/questions${qs ? `?${qs}` : ''}`)
  },

  probeModels(input: ProbeModelsIn): Promise<ProbeModelsOut> {
    return request('/api/llm/probe-models', jsonInit('POST', input))
  },
}

/** SSE 流地址（原生 EventSource 协议，fetch 封装不适用） */
export const streamUrl = (projectId: number) => `/api/projects/${projectId}/stream`

/** 题卡专用 SSE 流地址（ADR-018 决策 5 单通道修订：只收 question_cards_changed 空 payload 信号，数据一律 GET 重拉） */
export const questionsStreamUrl = (projectId: number) => `/api/projects/${projectId}/stream/questions`
