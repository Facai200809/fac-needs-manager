//! useProjectStream：`/api/projects/{id}/stream` 七种命名事件 → 对话状态机
//!
//! 对话页只消费 hook 返回值，不接触 EventSource。
//! 要点（计划 03）：
//! - 后端是命名事件（event: chat_message 等），命名事件不触发 onmessage，
//!   必须逐事件 addEventListener，否则实时事件全部静默丢失
//! - 不手工管理 Last-Event-ID：EventSource 断线自动重连并携带最后 Event-ID，
//!   后端按消息 id 补拉；前端只做去重防御
//! - run_finished 的 summary / 乐观用户消息先落为本地消息（key="local-N"），
//!   回放消息到达时按 "role + 文本相同" 去重，避免刷新/重连后出现双份

import { useCallback, useEffect, useReducer, useRef } from 'react'
import { api, streamUrl } from '@/api'
import type {
  AgentDeltaEvent,
  AgentSuspendedEvent,
  ArtifactItem,
  ArtifactUpdatedEvent,
  ChatMessageEvent,
  ChatOut,
  QuestionnaireRound,
  QuestionnaireUpdatedEvent,
  RequirementUpdatedEvent,
  RunFailedEvent,
  RunFinishedEvent,
  RunStatusEvent,
  SealBlockedEvent,
  SuspendedCall,
} from '@/types'

/** run 生命周期（对话页状态条消费） */
export type RunPhase =
  | 'idle'
  | 'running'
  | 'waiting'
  | 'failed'
  | 'completed'
  | 'budget_exhausted'

export interface StreamState {
  /** 落定消息（回放 + run_finished 落定的本地 summary + 乐观用户消息） */
  messages: ChatMsg[]
  /** agent_delta 聚合中的助手气泡（当前回合正文；null = 无） */
  streamingText: string | null
  /** 当前回合思考增量（null = 无） */
  streamingThinking: string | null
  /** 已收口回合（工具开跑即定型；live 分轮渲染用） */
  streamingTurns: StreamTurn[]
  runStatus: RunPhase
  suspendedCalls: SuspendedCall[]
  connected: boolean
  /** run_failed 的错误信息（对话页展示错误条） */
  error: string | null
  /** 问卷轮次（REST 全量 + questionnaire_updated 增量，ADR-009） */
  questionnaires: QuestionnaireRound[]
  /** 问卷非 collecting 变更后待全量兜底刷新（items 答案需权威数据） */
  pendingQuestionnaireSync: boolean
  /** 产物列表（REST 全量 + artifact_updated 增量，ADR-012） */
  artifacts: ArtifactItem[]
  /** 最近一次 artifact_updated 事件（registered/overwritten；提示卡与静默刷新消费） */
  lastArtifactEvent: ArtifactUpdatedEvent | null
  /** 最近一次 requirement_updated 事件（确认引导卡消费，ADR-004 修订） */
  lastRequirementEvent: RequirementUpdatedEvent | null
  /** 最近一次 seal_blocked 事件（定稿阻断提示卡消费，ADR-015 修订）；新 run 启动即清除 */
  sealBlocked: SealBlockedEvent | null
}

export interface ChatMsg {
  /** 消息 id；本地落定消息用 "local-N" */
  key: string
  msg: ChatOut
}

/** live 已收口回合：一段 reasoning + 正文 + 工具调用名（工具开跑即定型进此结构） */
export interface StreamTurn {
  text: string
  thinking: string
  tools: string[]
}

type StreamAction =
  | { type: 'connected'; value: boolean }
  | { type: 'chat_message'; payload: ChatMessageEvent }
  | { type: 'run_status'; payload: RunStatusEvent }
  | { type: 'run_started' }
  | { type: 'optimistic_run_start' }
  | { type: 'agent_delta'; payload: AgentDeltaEvent }
  | { type: 'agent_suspended'; payload: AgentSuspendedEvent }
  | { type: 'run_finished'; payload: RunFinishedEvent }
  | { type: 'run_failed'; payload: RunFailedEvent }
  | { type: 'append_local_user'; content: string }
  | { type: 'clear_suspend' }
  | { type: 'sync'; messages: ChatMsg[] }
  | { type: 'questionnaire_updated'; payload: QuestionnaireUpdatedEvent }
  | { type: 'sync_questionnaires'; rounds: QuestionnaireRound[] }
  | { type: 'artifact_updated'; payload: ArtifactUpdatedEvent }
  | { type: 'sync_artifacts'; items: ArtifactItem[] }
  | { type: 'requirement_updated'; payload: RequirementUpdatedEvent }
  | { type: 'seal_blocked'; payload: SealBlockedEvent }
  | { type: 'reset' }

const initialState: StreamState = {
  messages: [],
  streamingText: null,
  streamingThinking: null,
  streamingTurns: [],
  runStatus: 'idle',
  suspendedCalls: [],
  connected: false,
  error: null,
  questionnaires: [],
  pendingQuestionnaireSync: false,
  artifacts: [],
  lastArtifactEvent: null,
  lastRequirementEvent: null,
  sealBlocked: null,
}

/** 提取消息的纯文本（text 块合并），用于本地消息与回放消息的去重比对 */
function messageText(msg: ChatOut): string {
  return msg.content
    .filter((b) => b.type === 'text')
    .map((b) => (b.type === 'text' ? b.text : ''))
    .join('\n')
}

/** 本地计数器 key（模块级自增即可，key 只需唯一） */
let localSeq = 0

function reducer(state: StreamState, action: StreamAction): StreamState {
  switch (action.type) {
    case 'connected':
      return { ...state, connected: action.value }
    case 'reset':
      return initialState

    case 'chat_message': {
      const p = action.payload
      const incoming: ChatOut = {
        id: p.id,
        role: p.role as ChatOut['role'],
        content: p.content,
        runId: p.runId,
        batch: p.batch,
        turn: p.turn,
        createdAt: p.createdAt,
      }
      // 按 id 去重：EventSource 重连补拉可能重复推送
      const withoutSameId = state.messages.filter((m) => m.key !== `id-${p.id}`)
      // 本地消息去重：回放消息（role + 文本相同）是权威版本，丢弃本地乐观副本
      const text = messageText(incoming)
      const withoutLocalDup = withoutSameId.filter((m) => {
        if (!m.key.startsWith('local-')) return true
        return !(m.msg.role === incoming.role && messageText(m.msg) === text)
      })
      return { ...state, messages: [...withoutLocalDup, { key: `id-${p.id}`, msg: incoming }] }
    }

    case 'run_status': {
      const p = action.payload
      if (p.status === 'running') {
        return { ...state, runStatus: 'running' }
      }
      if (p.status === 'waiting') {
        const suspended = p.state?.suspendedCalls ?? []
        // 仅当确有挂起调用才进入 waiting 卡片态；
        // waiting 但无挂起明细（回放早期）保持现状，避免误清卡片
        if (suspended.length > 0) {
          return { ...state, runStatus: 'waiting', suspendedCalls: suspended }
        }
        return state
      }
      // 断线重连补发的终态：run 已完成（错过 run_finished 时据此自愈）
      if (p.status === 'completed' || p.status === 'budget_exhausted') {
        return {
          ...state,
          runStatus: 'completed',
          streamingText: null,
          streamingThinking: null,
          streamingTurns: [],
          suspendedCalls: [],
        }
      }
      // 回放/重连补发的失败态：error 由 run_status payload 还原（落库于 run.summary）；
      // 无 error 时留旧值或 null，由页面显示通用失败提示
      if (p.status === 'failed') {
        return {
          ...state,
          runStatus: 'failed',
          streamingText: null,
          streamingThinking: null,
          streamingTurns: [],
          suspendedCalls: [],
          error: p.error ?? state.error,
        }
      }
      // 未知 status（如 PgListener 失败的 listen_unavailable）：容错不动 runStatus
      return state
    }

    case 'run_started':
      return {
        ...state,
        runStatus: 'running',
        streamingText: null,
        streamingThinking: null,
        streamingTurns: [],
        suspendedCalls: [],
        error: null,
        // 新 run 启动即清卡：阻断是否仍成立由本轮 baseline_seal 重新判定再 NOTIFY
        sealBlocked: null,
      }

    case 'optimistic_run_start':
      // 发送成功后的乐观 running 态：填补消息入队 → run_started 事件的
      // 真空期（无任何运行反馈）；随后 SSE 事件接管为权威状态
      return {
        ...state,
        runStatus: 'running',
        streamingText: null,
        streamingThinking: null,
        streamingTurns: [],
        suspendedCalls: [],
        error: null,
        sealBlocked: null,
      }

    case 'agent_delta': {
      const p = action.payload
      // 按块分型累积：工具开跑即把当前回合（reasoning+正文）定型，前端分轮渲染
      if (p.kind === 'tool') {
        const text = state.streamingText ?? ''
        const thinking = state.streamingThinking ?? ''
        if (text.length === 0 && thinking.length === 0 && state.streamingTurns.length > 0) {
          // 同回合并行工具：追加到最近一个回合
          const turns = state.streamingTurns.slice()
          const last = turns[turns.length - 1]
          turns[turns.length - 1] = { ...last, tools: [...last.tools, p.name] }
          return { ...state, streamingTurns: turns }
        }
        return {
          ...state,
          streamingTurns: [...state.streamingTurns, { text, thinking, tools: [p.name] }],
          streamingText: null,
          streamingThinking: null,
        }
      }
      if (p.kind === 'reasoning') {
        return {
          ...state,
          streamingThinking: (state.streamingThinking ?? '') + p.text,
        }
      }
      return { ...state, streamingText: (state.streamingText ?? '') + p.text }
    }

    case 'agent_suspended':
      return { ...state, runStatus: 'waiting', suspendedCalls: action.payload }

    case 'run_finished': {
      const summary = action.payload.summary ?? ''
      const localMsg: ChatOut = {
        id: -1,
        role: 'assistant',
        content: [{ type: 'text', text: summary }],
        runId: null,
        batch: null,
        turn: null,
        createdAt: Date.now(),
      }
      return {
        ...state,
        // summary 落定为本地消息（不落定则完成瞬间消息会"消失"）；
        // 后续回放的正式消息按 role+文本去重（chat_message 分支）
        messages:
          summary.trim().length > 0
            ? [...state.messages, { key: `local-${++localSeq}`, msg: localMsg }]
            : state.messages,
        streamingText: null,
        streamingThinking: null,
        streamingTurns: [],
        suspendedCalls: [],
        runStatus: action.payload.status, // completed | budget_exhausted
      }
    }

    case 'run_failed':
      return {
        ...state,
        runStatus: 'failed',
        streamingText: null,
        streamingThinking: null,
        streamingTurns: [],
        error: action.payload.error,
      }

    case 'append_local_user': {
      const localMsg: ChatOut = {
        id: -1,
        role: 'user',
        content: [{ type: 'text', text: action.content }],
        runId: null,
        batch: null,
        turn: null,
        createdAt: Date.now(),
      }
      // sendChat 成功后乐观追加（后端已落库，刷新即回放）
      return { ...state, messages: [...state.messages, { key: `local-${++localSeq}`, msg: localMsg }] }
    }

    case 'clear_suspend':
      return { ...state, suspendedCalls: [] }

    case 'sync': {
      // 权威消息全量替换（回放消息以 "id-{id}" 为 key，本地乐观副本被权威版本顶替）；
      // 流式态同步清空——live 气泡的内容已由权威消息接管，避免同内容双份并存
      return {
        ...state,
        messages: action.messages,
        streamingText: null,
        streamingThinking: null,
        streamingTurns: [],
      }
    }

    case 'questionnaire_updated': {
      // 按 roundId 增量更新状态与进度；items 答案等明细由全量兜底刷新（见 hook effect）
      const p = action.payload
      const known = state.questionnaires.some((r) => r.id === p.roundId)
      const questionnaires = known
        ? state.questionnaires.map((r) =>
            r.id === p.roundId ? { ...r, status: p.status, progress: p.progress } : r,
          )
        : state.questionnaires
      // 未知轮次或非 collecting 变更（提交/取代/作废）都需要权威明细
      const needsSync = !known || p.status !== 'collecting'
      return { ...state, questionnaires, pendingQuestionnaireSync: needsSync }
    }

    case 'sync_questionnaires':
      return { ...state, questionnaires: action.rounds, pendingQuestionnaireSync: false }

    case 'artifact_updated': {
      // registered → 追加新产物；overwritten → 就地更新（同 (基线,类型) 覆盖，无重复行）。
      // payload 自带 fileName/relativePath/updatedAt，增量落位免二次拉取
      const p = action.payload
      const item: ArtifactItem = {
        id: p.artifactId,
        baselineId: p.baselineId,
        baselineVersionNo: p.versionNo,
        artifactType: p.artifactType,
        typeLabel: p.typeLabel,
        fileName: p.fileName,
        relativePath: p.relativePath,
        createdAt: p.updatedAt,
        updatedAt: p.updatedAt,
      }
      const known = state.artifacts.some((a) => a.id === item.id)
      return {
        ...state,
        artifacts: known
          ? state.artifacts.map((a) => (a.id === item.id ? item : a))
          : [...state.artifacts, item],
        lastArtifactEvent: p,
      }
    }

    case 'sync_artifacts':
      return { ...state, artifacts: action.items }

    case 'requirement_updated':
      // 确认引导卡消费最新事件；看板页经独立 useRequirementEvents 刷新
      return { ...state, lastRequirementEvent: action.payload }

    case 'seal_blocked':
      // 定稿阻断提示卡（ADR-015 修订）：baseline_seal 审计不通过，工具直接 NOTIFY
      return { ...state, sealBlocked: action.payload }
  }
}

/** SSE 命名事件（与 runner.rs EV_* 常量及 sse.rs 回放段一一对应） */
const EVENT_NAMES = [
  'chat_message',
  'run_status',
  'run_started',
  'agent_delta',
  'agent_suspended',
  'run_finished',
  'run_failed',
  'questionnaire_updated',
  'artifact_updated',
  'requirement_updated',
  'seal_blocked',
] as const

export function useProjectStream(projectId: number | null): {
  state: StreamState
  /** sendChat 成功后乐观追加用户消息 */
  appendLocalUserMessage(content: string): void
  /** sendChat 成功后乐观置 running 态（填补入队 → run_started 的真空期） */
  optimisticRunStart(): void
  /** 答复提交后立即收起挂起卡片（不等 run_started） */
  clearSuspend(): void
} {
  const [state, dispatch] = useReducer(reducer, initialState)

  /** 发送成功后的乐观 running 态（真源仍以 SSE 事件为准） */
  const optimisticRunStart = useCallback(() => {
    dispatch({ type: 'optimistic_run_start' })
  }, [])
  const sourceRef = useRef<EventSource | null>(null)

  useEffect(() => {
    // App 壳的选中项目可为空：保持 idle，不建连接
    if (projectId == null) {
      dispatch({ type: 'reset' })
      return
    }

    dispatch({ type: 'reset' })
    const es = new EventSource(streamUrl(projectId))
    sourceRef.current = es

    es.onopen = () => dispatch({ type: 'connected', value: true })
    es.onerror = () => dispatch({ type: 'connected', value: false })

    const parse = (e: MessageEvent): unknown => {
      try {
        return JSON.parse(e.data)
      } catch {
        return null
      }
    }
    // batch=0 是原型等系统管线 run 的专属批次（ADR-021）：对话页零侵入——
    // run 生命周期事件带 batch===0 的一律忽略（无 batch 字段的聊天事件照常消费）
    const isSystemRun = (p: unknown): boolean =>
      typeof p === 'object' &&
      p !== null &&
      (p as { batch?: number }).batch === 0
    // 事件名 → action 映射（parse 失败的事件静默丢弃）
    const handlers: Record<(typeof EVENT_NAMES)[number], (e: MessageEvent) => void> = {
      chat_message: (e) => {
        const p = parse(e) as ChatMessageEvent | null
        if (p) dispatch({ type: 'chat_message', payload: p })
      },
      run_status: (e) => {
        const p = parse(e) as RunStatusEvent | null
        if (p && !isSystemRun(p)) dispatch({ type: 'run_status', payload: p })
      },
      run_started: (e) => {
        const p = parse(e) as { batch?: number } | null
        if (p && !isSystemRun(p)) dispatch({ type: 'run_started' })
      },
      agent_delta: (e) => {
        const p = parse(e) as AgentDeltaEvent | null
        // batch=0 是原型等系统管线 run 的过程流（ADR-021）：对话页零侵入，忽略
        if (p && !isSystemRun(p)) dispatch({ type: 'agent_delta', payload: p })
      },
      agent_suspended: (e) => {
        const p = parse(e) as AgentSuspendedEvent | null
        if (Array.isArray(p)) dispatch({ type: 'agent_suspended', payload: p })
      },
      run_finished: (e) => {
        const p = parse(e) as RunFinishedEvent | null
        if (p && !isSystemRun(p)) dispatch({ type: 'run_finished', payload: p })
      },
      run_failed: (e) => {
        const p = parse(e) as RunFailedEvent | null
        if (p && !isSystemRun(p)) dispatch({ type: 'run_failed', payload: p })
      },
      questionnaire_updated: (e) => {
        const p = parse(e) as QuestionnaireUpdatedEvent | null
        if (p) dispatch({ type: 'questionnaire_updated', payload: p })
      },
      artifact_updated: (e) => {
        const p = parse(e) as ArtifactUpdatedEvent | null
        if (p) dispatch({ type: 'artifact_updated', payload: p })
      },
      requirement_updated: (e) => {
        const p = parse(e) as RequirementUpdatedEvent | null
        if (p) dispatch({ type: 'requirement_updated', payload: p })
      },
      seal_blocked: (e) => {
        const p = parse(e) as SealBlockedEvent | null
        if (p) dispatch({ type: 'seal_blocked', payload: p })
      },
    }
    for (const name of EVENT_NAMES) {
      es.addEventListener(name, handlers[name])
    }

    return () => {
      for (const name of EVENT_NAMES) {
        es.removeEventListener(name, handlers[name])
      }
      es.close()
      sourceRef.current = null
    }
  }, [projectId])

  const appendLocalUserMessage = useCallback((content: string) => {
    dispatch({ type: 'append_local_user', content })
  }, [])
  const clearSuspend = useCallback(() => {
    dispatch({ type: 'clear_suspend' })
  }, [])

  // 问卷全量加载：进入项目时拉一次；SSE 非 collecting 变更（提交/取代/作废/未知轮次）
  // 与 waiting 态翻转（断线重连自愈）时重拉兜底
  const pendingSyncRef = useRef(state.pendingQuestionnaireSync)
  useEffect(() => {
    if (projectId == null) return
    const shouldFetch = pendingSyncRef.current !== state.pendingQuestionnaireSync
      ? state.pendingQuestionnaireSync
      : true
    pendingSyncRef.current = state.pendingQuestionnaireSync
    if (!shouldFetch) return
    api
      .fetchQuestionnaires(projectId)
      .then((rounds) => dispatch({ type: 'sync_questionnaires', rounds }))
      .catch(() => {})
  }, [projectId, state.pendingQuestionnaireSync, state.runStatus])

  // 产物全量加载：进入项目时拉一次（增量由 artifact_updated 驱动）
  useEffect(() => {
    if (projectId == null) return
    api
      .listArtifacts(projectId)
      .then((items) => dispatch({ type: 'sync_artifacts', items }))
      .catch(() => {})
  }, [projectId])

  // 消息自愈：worker 只 NOTIFY run 生命周期事件（无 chat_message），live 阶段
  // 落库消息前端不可见。挂起（问答面板需要 tool_use 消息）与收口（面板需要
  // tool_result / 答复消息）时从 REST 拉权威消息全量替换。
  const statusRef = useRef(state.runStatus)
  useEffect(() => {
    if (state.runStatus === statusRef.current) return
    statusRef.current = state.runStatus
    if (
      projectId == null ||
      !['waiting', 'completed', 'budget_exhausted', 'failed'].includes(state.runStatus)
    ) {
      return
    }
    api
      .listChat(projectId)
      .then((rows) =>
        dispatch({
          type: 'sync',
          messages: rows.map((m) => ({ key: `id-${m.id}`, msg: m })),
        }),
      )
      .catch(() => {})
  }, [state.runStatus, projectId])

  return { state, appendLocalUserMessage, optimisticRunStart, clearSuspend }
}
