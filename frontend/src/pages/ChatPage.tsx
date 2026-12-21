//! 对话页（核心页）：SplitShell 工作台框架 + 消息流 + 流式气泡 + 输入发送 + 挂起卡片
//!
//! 组装（SplitShell 来自 devl.dev/screens/split-shell，经自有化改造）：
//! - 左侧任务栏 = 历史对话轮次（按 runId 分组，点击定位到该轮首条消息）
//! - 中间会话正文经 children 注入：状态行 + 消息流 + 流式气泡 + 挂起卡片 + 输入区
//! - 右侧工作面板可拖拽 / 方向键微调（问卷 / 材料 / 产物 页签）
//!   （当前为示例数据，待后端暴露工具事件后接入）
//! - 答复就是发消息：后端 chat 判定规则（run waiting → Resume）对前端透明，
//!   统一走 handleSend，不区分"发消息"与"答复"
//! - 流式气泡独立于消息流：streamingText 以 devl streamed-reply 适配版渲染
//!   （逐词浮现 + 光标），run_started 清空、run_finished 落定（状态机保证）
//! - 输入区复用 devl prompt-bar 适配版：自增高输入 + 会话模型菜单 + 动画发送键
//! - 版式：会话是居中栏（max-w-3xl）对话——用户发言为墨蓝块（右下角收口），
//!   agent 正文套灰底气泡（左下角收口，Markdown 渲染，按 turn 虚线分轮）
//! - 自动滚底：新消息/delta 到达时滚动到底，用户上滚则暂停（读历史不被打扰）

import { useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { CircleAlert, ListChecks, LoaderCircle, MessagesSquare, MousePointerClick } from 'lucide-react'
import { api } from '@/api'
import AnsweredRoundCard from '@/components/AnsweredRoundCard'
import { ArtifactHintCard } from '@/components/ArtifactHintCard'
import { ArtifactPreviewSheet } from '@/components/artifact-preview-sheet'
import { ArtifactsPanel } from '@/components/artifacts-panel'
import AskUserCard, { type AskCallView } from '@/components/AskUserCard'
import InterviewQuestionsPanel from '@/components/InterviewQuestionsPanel'
import { Markdown } from '@/components/markdown'
import MessageBlocks, { AgentTurns, type AgentTurnTexts } from '@/components/MessageBlocks'
import { PromptBar, type PromptBarModel } from '@/components/prompt-bar'
import { RequirementHintCard } from '@/components/requirement-hint-card'
import { ToolTagRow } from '@/components/tool-call-tags'
import { openRequirementKey, pendingPromptKey } from '@/lib/requirement-transfer'
import {
  SegmentedControl,
  SegmentedControlItem,
} from '@/components/ui/segmented-control'
import { SplitShell, type WorkspaceTask } from '@/components/split-shell'
import { WorkingProcess, type ProcessStep } from '@/components/working-process'
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from '@/components/ui/empty'
import { useProjectStream, type ChatMsg } from '@/hooks/useProjectStream'
import type {
  AnswerItem,
  ArtifactItem,
  ArtifactUpdatedEvent,
  ChatOut,
  LlmModelOut,
  ProjectOut,
  QuestionnaireRound,
  RequirementUpdatedEvent,
  SealBlockedStatus,
} from '@/types'

export interface ChatPageProps {
  selectedProjectId: number | null
}

/** 历史对话轮次条目：一次 run = 一轮对话 */
interface RunGroup {
  runId: number
  /** 该轮首条用户消息文本（截断展示；缺省回落到轮次序号） */
  label: string | null
  createdAt: number
  /** 滚动定位锚点：该轮首条消息的 key */
  firstKey: string
}

/** 提取消息纯文本（text 块合并），用于轮次摘要 */
function textOf(msg: ChatOut): string {
  return msg.content
    .filter((b) => b.type === 'text')
    .map((b) => (b.type === 'text' ? b.text : ''))
    .join('')
}

/** live 思考步骤标签：增量首行非空行截 80 字符（与落定版 reasoningLabel 同款式） */
function liveThinkingLabel(text: string): string {
  const line = text
    .split('\n')
    .map((l) => l.trim())
    .find((l) => l.length > 0)
  if (!line) return '思考中…'
  return line.length > 80 ? `${line.slice(0, 80)}…` : line
}

/** live 思考全文 detail：内容超长出滚动条时随增量保持贴底 */
function LiveThinkingDetail({ text }: { text: string }) {
  const ref = useRef<HTMLPreElement | null>(null)
  useEffect(() => {
    const el = ref.current
    if (el) el.scrollTop = el.scrollHeight
  }, [text])
  return (
    <pre
      className="max-h-48 overflow-y-auto rounded-md bg-code p-2.5 font-mono text-xs whitespace-pre-wrap"
      ref={ref}
    >
      {text}
    </pre>
  )
}

/** 按 runId 聚出轮次（保持消息升序中的首次出现顺序；runId 为空的消息不计入） */
function groupByRun(messages: ChatMsg[]): RunGroup[] {
  const groups: RunGroup[] = []
  const byRun = new Map<number, RunGroup>()
  for (const m of messages) {
    const runId = m.msg.runId
    if (runId == null) continue
    let g = byRun.get(runId)
    if (g == null) {
      g = {
        runId,
        label: m.msg.role === 'user' && textOf(m.msg).trim() ? textOf(m.msg) : null,
        createdAt: m.msg.createdAt,
        firstKey: m.key,
      }
      byRun.set(runId, g)
      groups.push(g)
    } else if (g.label == null && m.msg.role === 'user' && textOf(m.msg).trim()) {
      g.label = textOf(m.msg)
    }
  }
  return groups
}

/** 简洁相对时间（任务栏轮次时间戳展示用） */
function relativeTime(ts: number): string {
  const diff = Date.now() - ts
  if (diff < 60_000) return '刚刚'
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)} 分钟前`
  if (diff < 86_400_000) return `${Math.floor(diff / 3_600_000)} 小时前`
  return new Date(ts).toLocaleDateString('zh-CN', { month: 'numeric', day: 'numeric' })
}

/** 消息流渲染项：普通消息（用户/系统）、历史 answer 块（只读降级）、或按 batch 聚合的 agent 组 */
type RenderItem =
  | { kind: 'msg'; key: string; msg: ChatOut }
  | { kind: 'legacy_answer'; key: string; msg: ChatOut }
  | { kind: 'agent'; key: string; process: ChatOut['content']; turns: AgentTurnTexts[] }

/**
 * 消息流聚合（问卷机制后契约，ADR-009）：
 * - 非用户消息按 batch 聚组（同一 run 批次）
 * - ask_user 的 tool_use / tool_result 不进聊天流时间线：问答统一在「问卷」页签呈现，
 *   聊天流仅渲染占位条（Q6）
 * - role=user 且含 answer 块的消息（历史遗留的结构化答复）降级为只读折叠卡片，
 *   不复活作答入口（Q5：不回填问卷，避免双通道提交）
 */
function mergeMessages(messages: ChatMsg[]): {
  items: RenderItem[]
  /** 消息 key → 渲染项 key（assistant/tool 消息聚合进 batch 组，锚点须落到组容器 DOM） */
  anchorOf: Map<string, string>
} {
  const askIds = new Set<string>()
  for (const m of messages) {
    for (const b of m.msg.content) {
      if (b.type === 'tool_use' && b.name === 'ask_user') askIds.add(b.id)
    }
  }

  const items: RenderItem[] = []
  const anchorOf = new Map<string, string>()
  const byBatch = new Map<string, Extract<RenderItem, { kind: 'agent' }>>()
  for (const m of messages) {
    if (m.msg.role !== 'assistant' && m.msg.role !== 'tool') {
      if (m.msg.role === 'user' && m.msg.content.some((b) => b.type === 'answer')) {
        items.push({ kind: 'legacy_answer', key: m.key, msg: m.msg })
        anchorOf.set(m.key, m.key)
        continue
      }
      items.push({ kind: 'msg', key: m.key, msg: m.msg })
      anchorOf.set(m.key, m.key)
      continue
    }
    const key = m.msg.batch != null ? `batch-${m.msg.batch}` : `solo-${m.key}`
    anchorOf.set(m.key, key)
    let group = byBatch.get(key)
    if (!group) {
      group = { kind: 'agent', key, process: [], turns: [] }
      byBatch.set(key, group)
      items.push(group)
    }
    for (const b of m.msg.content) {
      // ask_user 的提问与结果由问卷页签结构化呈现，不进聊天时间线
      if (b.type === 'tool_use' && b.name === 'ask_user') continue
      if (b.type === 'tool_result' && askIds.has(b.tool_use_id)) continue
      if (b.type === 'text') {
        const last = group.turns.at(-1)
        if (last && last.turn === m.msg.turn) last.texts.push(b.text)
        else group.turns.push({ turn: m.msg.turn, texts: [b.text] })
        continue
      }
      group.process.push(b)
    }
  }
  return { items, anchorOf }
}

/** 问卷轮次 → 问答面板视图模型（复用 AskUserCard 渲染，数据源换为问卷 DTO） */
function roundToAskCall(round: QuestionnaireRound): AskCallView {
  return {
    toolUseId: `round-${round.id}`,
    questions: round.items.map((it) => ({
      questionId: it.questionKey,
      // 人话版优先（ADR-016），旧轮次/翻译回退轮 fallback 原版
      text: it.displayQuestion ?? it.question,
      options: it.displayOptions ?? it.options,
      multiSelect: it.multiSelect,
    })),
    // 非 collecting 轮以历史态回显（skipped 记"（用户跳过）"，与 tool_result 口径一致）
    result:
      round.status === 'collecting'
        ? null
        : JSON.stringify(
            round.items
              .filter((it) => it.status !== 'unanswered')
              .map((it) => ({
                questionId: it.questionKey,
                answer: it.displayAnswer ?? it.answer ?? '（用户跳过）',
              })),
          ),
  }
}

export default function ChatPage(props: ChatPageProps) {
  const { state, appendLocalUserMessage, optimisticRunStart, clearSuspend } = useProjectStream(
    props.selectedProjectId,
  )
  const [models, setModels] = useState<LlmModelOut[]>([])
  const [projectName, setProjectName] = useState<string | null>(null)
  /** 管线模式（ADR-018）：interview 模式右侧面板首页签渲染访谈题卡 */
  const [projectMode, setProjectMode] = useState<ProjectOut['mode'] | null>(null)
  const [sending, setSending] = useState(false)
  const [sendError, setSendError] = useState<string | null>(null)
  /** 工作面板页签（受控：占位条点击切到问卷） */
  const [panelTab, setPanelTab] = useState('asks')
  /** 问卷提交失败信息（页签内展示 409/400 缺失 key） */
  const [qSubmitError, setQSubmitError] = useState<string | null>(null)
  /** 错误报告复制反馈 */
  const [errCopied, setErrCopied] = useState(false)
  /** 预览 Sheet 当前产物（产物卡 / 提示卡点击打开） */
  const [previewItem, setPreviewItem] = useState<ArtifactItem | null>(null)
  /** 对话内新登记产物提示卡（SSE registered 驱动；overwritten 静默） */
  const [hintItem, setHintItem] = useState<ArtifactItem | null>(null)
  /** 确认引导卡（SSE requirement_updated(drafted) 驱动，ADR-004 修订） */
  const [reqHint, setReqHint] = useState<{ id: number; title: string } | null>(null)

  // 定稿阻断展示态（ADR-015 修订）：REST 推导真源做刷新/重连兜底——
  // SSE seal_blocked 只管实时提醒；run 收口 / 需求确认 / 问卷提交后重拉
  const [sealBlockedDerived, setSealBlockedDerived] = useState<SealBlockedStatus | null>(null)
  useEffect(() => {
    if (props.selectedProjectId == null) {
      setSealBlockedDerived(null)
      return
    }
    api
      .fetchSealBlocked(props.selectedProjectId)
      .then(setSealBlockedDerived)
      .catch(() => {})
  }, [props.selectedProjectId, state.runStatus, state.lastRequirementEvent, state.questionnaires])
  /** 出卡条件 = 本会话收到过事件（实时）或推导态仍成立（刷新兜底） */
  const showSealBlocked = state.sealBlocked != null || (sealBlockedDerived?.blocked ?? false)
  /** 修改意见宏预填（sessionStorage 一次性消费） */
  const [promptPrefill, setPromptPrefill] = useState<string | undefined>(undefined)
  const navigate = useNavigate()

  const scrollRef = useRef<HTMLDivElement>(null)
  // 用户上滚（距底 > 80px）即暂停自动滚底，滚回底部恢复
  const stickBottomRef = useRef(true)

  useEffect(() => {
    // 会话级 LLM 选项（调试用）
    api.listModels().then(setModels).catch(() => {})
  }, [])

  useEffect(() => {
    // 面包屑展示当前项目名
    if (props.selectedProjectId == null) {
      setProjectName(null)
      setProjectMode(null)
      return
    }
    api
      .getProject(props.selectedProjectId)
      .then((p) => {
        setProjectName(p.name)
        setProjectMode(p.mode)
      })
      .catch(() => {})
  }, [props.selectedProjectId])

  // PromptBar 模型菜单项：空 id = 服务端默认；启用中的模型以 provider 作提示
  const modelOptions = useMemo<PromptBarModel[]>(
    () => [
      { id: '', name: '默认（服务端配置）' },
      ...models
        .filter((m) => m.enabled)
        .map((m) => ({ id: `${m.provider}|${m.name}`, name: m.name, hint: m.provider })),
    ],
    [models],
  )

  // 新消息 / 流式增量 / running 态翻转（思考气泡出现）时滚底
  useEffect(() => {
    if (!stickBottomRef.current) return
    scrollRef.current?.scrollTo({ top: scrollRef.current.scrollHeight })
  }, [
    state.messages.length,
    state.streamingText,
    state.streamingThinking,
    state.streamingTurns.length,
    state.suspendedCalls,
    state.runStatus,
  ])

  function handleScroll() {
    const el = scrollRef.current
    if (!el) return
    stickBottomRef.current =
      el.scrollHeight - el.scrollTop - el.clientHeight < 80
  }

  async function handleSend(content: string, modelId = '') {
    const pid = props.selectedProjectId
    if (pid == null || !content || sending) return
    // "provider|model" 复合 id；空串 = 走服务端默认
    const [providerName, modelName] = modelId.split('|')
    setSending(true)
    setSendError(null)
    try {
      await api.sendChat(pid, {
        content,
        ...(providerName ? { provider: providerName } : {}),
        ...(modelName ? { model: modelName } : {}),
      })
      appendLocalUserMessage(content)
      // 乐观锁：立即转 running 态填补"入队 → run_started/首字"真空期，
      // 真源仍以 SSE 事件为准（run_failed 会翻回 failed 态）
      optimisticRunStart()
      clearSuspend() // 答复场景：立即收起卡片，Resume 流程由 SSE 事件接续呈现
    } catch (e) {
      setSendError(e instanceof Error ? e.message : String(e))
    } finally {
      setSending(false)
    }
  }

  /** 问卷页签提交：答卷走独立 submit 接口（ADR-009），未答题显式 skip */
  async function handleAskSubmit(round: QuestionnaireRound, answers: AnswerItem[]) {
    const pid = props.selectedProjectId
    if (pid == null) return
    const answeredKeys = new Set(answers.map((a) => a.questionId))
    setQSubmitError(null)
    try {
      await api.submitAnswers(pid, round.id, {
        answers: [
          ...answers.map((a) => ({ questionKey: a.questionId, answer: a.answer })),
          // 后端要求覆盖全部 question_key：未答题显式 skip（Q4 决议）
          ...round.items
            .filter((it) => !answeredKeys.has(it.questionKey))
            .map((it) => ({ questionKey: it.questionKey, answer: '', skip: true })),
        ],
      })
      // 提交成功不本地改状态：等 questionnaire_updated 事件回推（真源一致），失败靠页签重拉兜底；
      // 乐观 running：Resume 入队 → run_started 事件间渲染"思考中"占位卡，真源仍以 SSE 为准
      optimisticRunStart()
    } catch (e) {
      setQSubmitError(e instanceof Error ? e.message : String(e))
    }
  }

  const runGroups = useMemo(() => groupByRun(state.messages), [state.messages])
  // runId → 对话序号（1 起，按消息升序首次出现顺序），供问卷注脚「第x次对话」使用
  const runNoById = useMemo(
    () => new Map(runGroups.map((g, i) => [g.runId, i + 1])),
    [runGroups],
  )
  const { items: renderItems, anchorOf } = useMemo(
    () => mergeMessages(state.messages),
    [state.messages],
  )

  // 收集中的最新轮次（占位条进度 + 可作答判定）
  const collectingRound = useMemo(
    () =>
      [...state.questionnaires]
        .filter((r) => r.status === 'collecting')
        .sort((a, b) => b.createdAt - a.createdAt)[0] ?? null,
    [state.questionnaires],
  )

  // 产物提示卡：仅新登记（registered）出卡；覆盖更新（overwritten）静默——
  // 同 (基线,类型) 覆盖是正常动作，不重复打扰；若覆盖的正是提示卡所指产物则收卡
  const lastArtifactEvent = state.lastArtifactEvent
  const processedArtifactRef = useRef<ArtifactUpdatedEvent | null>(null)
  useEffect(() => {
    if (!lastArtifactEvent || processedArtifactRef.current === lastArtifactEvent) return
    processedArtifactRef.current = lastArtifactEvent
    if (lastArtifactEvent.action === 'registered') {
      setHintItem({
        id: lastArtifactEvent.artifactId,
        baselineId: lastArtifactEvent.baselineId,
        baselineVersionNo: lastArtifactEvent.versionNo,
        artifactType: lastArtifactEvent.artifactType,
        typeLabel: lastArtifactEvent.typeLabel,
        fileName: lastArtifactEvent.fileName,
        relativePath: lastArtifactEvent.relativePath,
        createdAt: lastArtifactEvent.updatedAt,
        updatedAt: lastArtifactEvent.updatedAt,
      })
    } else if (hintItem && hintItem.id === lastArtifactEvent.artifactId) {
      setHintItem(null)
    }
  }, [lastArtifactEvent, hintItem])

  // 切项目清空预览与提示卡
  useEffect(() => {
    setPreviewItem(null)
    setHintItem(null)
    setReqHint(null)
    setInterviewPanelTab('cards')
    processedArtifactRef.current = null
    processedRequirementRef.current = null
  }, [props.selectedProjectId])

  // 确认引导卡：requirement_updated(drafted) 出卡（问卷答案已齐的建议确认场景），
  // 其他状态（confirmed/baselined）若指向同一提示条则收卡；payload 无 title，
  // 惰性补拉一次详情（失败静默，刷新兜底）
  const lastRequirementEvent = state.lastRequirementEvent
  const processedRequirementRef = useRef<RequirementUpdatedEvent | null>(null)
  useEffect(() => {
    if (!lastRequirementEvent || processedRequirementRef.current === lastRequirementEvent) return
    processedRequirementRef.current = lastRequirementEvent
    const pidNow = props.selectedProjectId
    if (pidNow == null) return
    if (lastRequirementEvent.status === 'drafted') {
      api
        .getRequirement(pidNow, lastRequirementEvent.requirementId)
        .then((d) => setReqHint({ id: d.id, title: d.title }))
        .catch(() => {})
    } else if (reqHint && reqHint.id === lastRequirementEvent.requirementId) {
      setReqHint(null)
    }
  }, [lastRequirementEvent, reqHint, props.selectedProjectId])

  // 修改意见宏（RequirementsPage → 跨页传递）：挂载/切项目时读入输入框并清除
  useEffect(() => {
    if (props.selectedProjectId == null) return
    const pending = sessionStorage.getItem(pendingPromptKey(props.selectedProjectId))
    if (pending != null) {
      sessionStorage.removeItem(pendingPromptKey(props.selectedProjectId))
      setPromptPrefill(pending)
    }
  }, [props.selectedProjectId])

  /** 确认引导卡动作：写跨页传递 → 跳看板并打开对应条目抽屉 */
  function goConfirmRequirement(rid: number) {
    const pidNow = props.selectedProjectId
    if (pidNow == null) return
    sessionStorage.setItem(openRequirementKey(pidNow), String(rid))
    navigate('/requirements')
  }

  // 问卷页签筛选：全部 | 已答（已提交轮）| 未答（收集中轮）；取代/作废轮仅在"全部"可见
  const [qFilter, setQFilter] = useState<'all' | 'answered' | 'unanswered'>('all')
  /** interview 模式复合视图子页签（ADR-019：定稿确认卷出现前不打扰，默认题卡） */
  const [interviewPanelTab, setInterviewPanelTab] = useState<'cards' | 'questionnaire'>('cards')

  // 问卷列表视图（questionnaire 模式主视图；interview 模式确认卷出现时原样复用，
  // 组件与筛选逻辑零改动——ADR-019 决策 1 修订后确认卷 purpose=baseline_seal
  // 全模式统一落 questionnaire_round，同一渲染路径覆盖）
  const questionnaireContent = useMemo(() => {
    const rounds = [...state.questionnaires].sort((a, b) => b.createdAt - a.createdAt)
    const answeredRounds = rounds.filter((r) => r.status === 'submitted')
    const collectingRounds = rounds.filter((r) => r.status === 'collecting')
    const visible =
      qFilter === 'all'
        ? rounds
        : qFilter === 'answered'
          ? answeredRounds
          : collectingRounds
    return (
      <div className="space-y-4 p-3">
        {qSubmitError && (
          <p className="rounded-md border border-destructive/25 bg-destructive/8 px-3 py-2 text-xs text-destructive">
            提交失败：{qSubmitError}
          </p>
        )}
        {state.questionnaires.length === 0 ? (
          <p className="py-6 text-center text-muted-foreground text-xs leading-5">
            Agent 澄清提问与你的回答会汇总在这里
          </p>
        ) : (
          // 筛选器固定在页签滚动容器顶部，不随列表滚动（负 margin 铺满背景带）
          <div className="sticky top-0 z-10 -mx-3 bg-card -mt-3 px-3 pt-3 pb-2">
            <SegmentedControl className="w-full justify-center" size="sm">
              <SegmentedControlItem
                className="flex-1"
                data-checked={qFilter === 'all' || undefined}
                onClick={() => setQFilter('all')}
              >
                全部 {rounds.length}
              </SegmentedControlItem>
              <SegmentedControlItem
                className="flex-1"
                data-checked={qFilter === 'answered' || undefined}
                onClick={() => setQFilter('answered')}
              >
                已答 {answeredRounds.length}
              </SegmentedControlItem>
              <SegmentedControlItem
                className="flex-1"
                data-checked={qFilter === 'unanswered' || undefined}
                onClick={() => setQFilter('unanswered')}
              >
                未答 {collectingRounds.length}
              </SegmentedControlItem>
            </SegmentedControl>
          </div>
        )}
        {visible.length === 0 && state.questionnaires.length > 0 && (
          <p className="py-6 text-center text-muted-foreground text-xs leading-5">
            {qFilter === 'answered' ? '暂无已提交的问卷' : '暂无待回答的问卷'}
          </p>
        )}
        {visible.map((round) => {
          if (round.status === 'submitted') {
            // 已提交轮：印章只读卡片（答案 + 已答/已跳过 印痕），不复活作答入口
            return (
              <AnsweredRoundCard
                convNo={runNoById.get(round.runId)}
                key={round.id}
                round={round}
                turn={round.turn}
              />
            )
          }
          if (round.status === 'collecting') {
            return (
              <AskUserCard
                canAnswer={state.runStatus === 'waiting'}
                call={roundToAskCall(round)}
                key={round.id}
                onSubmit={(answers) => handleAskSubmit(round, answers)}
              />
            )
          }
          // superseded / invalidated：仅"全部"可见，折叠保留溯源
          return (
            <div
              className="rounded-lg border border-dashed px-3 py-2 text-muted-foreground text-xs"
              key={round.id}
            >
              {round.status === 'superseded' ? '已被新一轮问卷取代' : '已作废（run 已收口）'}
              {round.summary ? `：${round.summary}` : ''}
            </div>
          )
        })}
      </div>
    )
  }, [state.questionnaires, state.runStatus, qFilter, qSubmitError, runNoById])

  const asksContent = useMemo(() => {
    // 访谈模式（ADR-018 + ADR-019 决策 1 修订）：默认纯题卡视图；ask_user 出的
    // 问卷/定稿确认卷（purpose=baseline_seal 落 questionnaire_round）出现后，
    // 首页签切换为"题卡 + 问卷"复合视图——问卷视图复用 questionnaire 模式组件
    if (projectMode === 'interview' && props.selectedProjectId != null) {
      if (state.questionnaires.length === 0) {
        return (
          <InterviewQuestionsPanel
            onReply={(cardId) => setPromptPrefill(`对 访谈题卡 #${cardId} 回应如下：`)}
            projectId={props.selectedProjectId}
          />
        )
      }
      return (
        <div>
          {/* 复合视图子页签固定在滚动容器顶部，不随内容滚动 */}
          <div className="sticky top-0 z-10 bg-card px-3 pt-3 pb-2">
            <SegmentedControl className="w-full justify-center" size="sm">
              <SegmentedControlItem
                className="flex-1"
                data-checked={interviewPanelTab === 'cards' || undefined}
                onClick={() => setInterviewPanelTab('cards')}
              >
                题卡
              </SegmentedControlItem>
              <SegmentedControlItem
                className="flex-1"
                data-checked={interviewPanelTab === 'questionnaire' || undefined}
                onClick={() => setInterviewPanelTab('questionnaire')}
              >
                问卷 {state.questionnaires.length}
              </SegmentedControlItem>
            </SegmentedControl>
          </div>
          {interviewPanelTab === 'cards' ? (
            <InterviewQuestionsPanel
              onReply={(cardId) => setPromptPrefill(`对 访谈题卡 #${cardId} 回应如下：`)}
              projectId={props.selectedProjectId}
            />
          ) : (
            questionnaireContent
          )}
        </div>
      )
    }
    return questionnaireContent
  }, [projectMode, props.selectedProjectId, state.questionnaires.length, interviewPanelTab, questionnaireContent])

  // 产物页签内容：类型手风琴 + 卡片；点击卡片 → 预览 Sheet
  const artifactsContent = useMemo(
    () => <ArtifactsPanel items={state.artifacts} onPreview={setPreviewItem} />,
    [state.artifacts],
  )

  // 轮次 → SplitShell 任务：最新轮次按 run 状态标 running/waiting（表现区分：
  // running 转圈、waiting 静态沙漏），其余为已完成
  const tasks = useMemo<WorkspaceTask[]>(() => {
    const activeRunId = state.messages.at(-1)?.msg.runId ?? null
    return runGroups.map((g, i) => {
      const active = g.runId === activeRunId
      const taskState =
        active && state.runStatus === 'running'
          ? ('running' as const)
          : active && state.runStatus === 'waiting'
            ? ('waiting' as const)
            : ('done' as const)
      return {
        id: String(g.runId),
        title: g.label ?? `对话轮次 ${i + 1}`,
        state: taskState,
        time: relativeTime(g.createdAt),
      }
    })
  }, [runGroups, state.runStatus, state.messages])

  // 任务 id → 轮次，点击任务栏定位到该轮首条消息
  const runGroupById = useMemo(
    () => new Map(runGroups.map((g) => [String(g.runId), g])),
    [runGroups],
  )
  function handleTaskSelect(t: WorkspaceTask) {
    const g = runGroupById.get(t.id)
    if (g == null) return
    // 锚点经渲染项映射解析：assistant/tool 消息聚合进 batch 组，
    // 原始消息 key 的 DOM 不存在，须定位到组容器
    const anchor = anchorOf.get(g.firstKey) ?? g.firstKey
    document
      .getElementById(`msg-${anchor}`)
      ?.scrollIntoView({ behavior: 'smooth', block: 'start' })
  }

  if (props.selectedProjectId == null) {
    return (
      <Empty className="h-full w-full rounded-xl border-0 bg-card shadow-xs/5">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <MessagesSquare />
          </EmptyMedia>
          <EmptyTitle>从顶栏选择一个项目</EmptyTitle>
          <EmptyDescription>
            每个项目有一条独立会话，Agent 在会话里澄清需求并整理成结构化条目。
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    )
  }

  const isEmpty =
    state.messages.length === 0 &&
    state.streamingText == null &&
    state.streamingThinking == null &&
    state.streamingTurns.length === 0

  // live"思考与执行过程"：当前回合思考增量（active）+ 已收口回合的工具聚合标签（done）。
  // SSE 流里只有工具名（无 args/result），聚合为「已调用 + 别名 ×N」纯展示标签行
  const liveToolCounts: { name: string; count: number }[] = []
  for (const t of state.streamingTurns) {
    for (const name of t.tools) {
      const g = liveToolCounts.find((x) => x.name === name)
      if (g) g.count += 1
      else liveToolCounts.push({ name, count: 1 })
    }
  }
  const liveProcessSteps: ProcessStep[] = [
    ...(state.streamingThinking != null && state.streamingThinking.trim().length > 0
      ? [
          {
            key: 'live-thinking',
            label: liveThinkingLabel(state.streamingThinking),
            state: 'active' as const,
            detail: <LiveThinkingDetail text={state.streamingThinking} />,
          },
        ]
      : []),
    ...(liveToolCounts.length > 0
      ? [
          {
            key: 'live-tools',
            label: '工具调用',
            state: 'done' as const,
            content: <ToolTagRow counts={liveToolCounts} />,
          },
        ]
      : []),
  ]

  // 已收口回合正文：复用 AgentTurns（分轮虚线 + Markdown），与落定版渲染一致
  const liveTurns = state.streamingTurns
    .map((t, i) => ({ turn: i + 1, texts: t.text.trim().length > 0 ? [t.text] : [] }))
    .filter((t) => t.texts.length > 0)

  return (
    <SplitShell
      asksContent={asksContent}
      asksLabel={projectMode === 'interview' ? '访谈' : undefined}
      artifactsContent={artifactsContent}
      breadcrumb={{ root: '需求工作台', title: projectName ?? '会话' }}
      className="h-full"
      onPanelTabChange={setPanelTab}
      onTaskSelect={handleTaskSelect}
      panelTab={panelTab}
      tasks={tasks}
    >
      <div className="flex h-full min-h-0 flex-col">

        {/* ── 会话文档：居中栏 ── */}
        <div
          ref={scrollRef}
          onScroll={handleScroll}
          className="no-scrollbar min-h-0 flex-1 overflow-y-auto"
        >
          <div className="mx-auto w-full max-w-3xl px-5 py-6">
            {isEmpty && (
              <div className="flex min-h-64 flex-col items-center justify-center text-center">
                <p className="font-heading text-[22px] font-bold">
                  把需求聊出来
                </p>
                <p className="mt-2.5 max-w-90 text-sm leading-6 text-muted-foreground">
                  描述你的项目或上传材料，Agent
                  会主动澄清，整理成结构化需求；过程中它会停下来向你提问。
                </p>
              </div>
            )}

            <div className="space-y-5">
              {renderItems.map((item) =>
                item.kind === 'msg' ? (
                  <MessageRow key={item.key} id={`msg-${item.key}`} role={item.msg.role}>
                    <MessageBlocks blocks={item.msg.content} />
                  </MessageRow>
                ) : item.kind === 'legacy_answer' ? (
                  // 旧 answer 块消息（历史遗留）：只读折叠卡片，不渲染作答交互（Q5）
                  <MessageRow key={item.key} id={`msg-${item.key}`} role="assistant">
                    <LegacyAnswerCard msg={item.msg} />
                  </MessageRow>
                ) : (
                  <MessageRow key={item.key} id={`msg-${item.key}`} role="assistant">
                    {item.process.length > 0 && <MessageBlocks blocks={item.process} />}
                    <AgentTurns turns={item.turns} />
                  </MessageRow>
                ),
              )}
              {/* 问卷占位条（Q6：纯前端状态，后端消息表零写入）：
                  ADR-010：由存在 collecting 轮驱动（不随 run 状态变动），
                  多卷并行时指向最新 collecting 轮；waiting 回放早期无轮次数据时
                  以挂起卡片兜底显示 */}
              {(collectingRound ||
                (state.runStatus === 'waiting' && state.suspendedCalls.length > 0)) && (
                <button
                  className="flex w-full cursor-pointer items-center gap-2 rounded-lg border border-dashed border-warning/40 bg-warning/8 px-3.5 py-2.5 text-start text-sm transition-colors hover:bg-warning/12"
                  onClick={() => {
                    setPanelTab('asks')
                    setInterviewPanelTab('questionnaire')
                  }}
                  type="button"
                >
                  <ListChecks className="size-4 shrink-0 text-warning" />
                  <span className="shrink-0">
                    Agent 已发起问卷
                    {collectingRound
                      ? `（${collectingRound.progress.answered}/${collectingRound.progress.total}）`
                      : ''}
                  </span>
                  <span className="ms-auto flex items-center gap-1 text-warning">
                    <MousePointerClick className="size-3.5 shrink-0" />
                    点击前往「问卷」页签作答
                  </span>
                </button>
              )}
              {/* 定稿阻断提示卡（ADR-015 修订）：baseline_seal 审计不通过或条目未确认时触发——
                  实时走 SSE seal_blocked，刷新/重连由 REST 推导态兜底重建；
                  缺口=仍有已回复未确认的需求，确认权在人；整条可点 → 跳需求看板确认 */}
              {showSealBlocked && (
                <button
                  className="flex w-full cursor-pointer items-center gap-2 rounded-lg border border-dashed border-[color:var(--semi-violet-1)] bg-[color:var(--semi-violet-0)] px-3.5 py-2.5 text-start text-sm transition-colors hover:bg-[color:var(--semi-violet-1)]"
                  onClick={() => navigate('/requirements')}
                  type="button"
                >
                  <CircleAlert className="size-4 shrink-0 text-[color:var(--semi-violet-6)]" />
                  <span className="shrink-0">基线定稿被拦下：尚有需求条目未确认</span>
                  <span className="ms-auto flex items-center gap-1 text-[color:var(--semi-violet-6)]">
                    <MousePointerClick className="size-3.5 shrink-0" />
                    点击前往「需求管理」确认需求
                  </span>
                </button>
              )}
              {/* 产物提示卡（ADR-012）：SSE artifact_updated(registered) 驱动，
                  整条可点 → 打开预览 Sheet；覆盖更新静默不出卡 */}
              {hintItem && <ArtifactHintCard item={hintItem} onOpen={setPreviewItem} />}
              {/* 确认引导卡（ADR-004 修订）：整条可点 → 跳看板并打开条目抽屉 */}
              {reqHint && (
                <RequirementHintCard
                  actionLabel="点击前往确认"
                  onAction={() => goConfirmRequirement(reqHint.id)}
                  text={`条目《${reqHint.title}》待确认，建议确认`}
                />
              )}
              {/* 流式区：与落定版同款结构——过程时间线独立卡片，正文单独气泡；
                  思考增量与工具开跑进时间线，正文 Markdown 实时追加，落定后由权威消息接管 */}
              {(state.streamingText != null ||
                state.streamingThinking != null ||
                state.streamingTurns.length > 0) && (
                <MessageRow role="assistant">
                  <div className="w-full space-y-2">
                    {liveProcessSteps.length > 0 && (
                      <WorkingProcess defaultOpen running steps={liveProcessSteps} />
                    )}
                    {(liveTurns.length > 0 ||
                      (state.streamingText != null &&
                        state.streamingText.trim().length > 0)) && (
                      <div className="w-full rounded-lg rounded-bl-xs bg-muted px-3.5 py-2.5">
                        {liveTurns.length > 0 && <AgentTurns turns={liveTurns} />}
                        {state.streamingText != null &&
                          state.streamingText.trim().length > 0 && (
                            <>
                              <Markdown>{state.streamingText}</Markdown>
                              {state.runStatus === 'running' && (
                                <div className="mt-1 flex items-center gap-2 text-muted-foreground text-xs">
                                  <LoaderCircle className="size-3 animate-spin motion-reduce:animate-none" />
                                  输出中…
                                </div>
                              )}
                            </>
                          )}
                      </div>
                    )}
                  </div>
                </MessageRow>
              )}
              {/* 思考气泡：running 态但尚无任何流式输出（乐观锁真空期 / 模型首字延迟），托底运行反馈 */}
              {state.runStatus === 'running' &&
                state.streamingText == null &&
                state.streamingThinking == null &&
                state.streamingTurns.length === 0 && (
                  <MessageRow role="assistant">
                    <div className="flex w-fit items-center gap-2 rounded-lg rounded-bl-xs bg-muted px-3.5 py-2.5 text-muted-foreground text-sm">
                      <LoaderCircle className="size-3.5 animate-spin motion-reduce:animate-none" />
                      正在思考…
                    </div>
                  </MessageRow>
                )}
              {(state.error || state.runStatus === 'failed') && (
                <div className="rounded-md border border-destructive/25 bg-destructive/8 px-3 py-2 text-sm text-destructive">
                  <div className="flex items-center gap-3">
                    <span className="font-medium">模型调用错误</span>
                    {state.error && (
                      <button
                        className="rounded border border-destructive/30 px-2 py-0.5 text-xs transition-colors hover:bg-destructive/10"
                        onClick={() => {
                          void navigator.clipboard
                            .writeText(state.error ?? '')
                            .then(() => setErrCopied(true))
                            .catch(() => {})
                        }}
                        type="button"
                      >
                        {errCopied ? '已复制' : '点击复制错误报告'}
                      </button>
                    )}
                  </div>
                  {/* 原始上游报错（落库还原，可直接复制给程序员排查） */}
                  {state.error && (
                    <p className="text-muted-foreground mt-1 text-xs leading-5 break-all whitespace-pre-wrap">
                      {state.error}
                    </p>
                  )}
                </div>
              )}
              {sendError && (
                <p className="rounded-md border border-destructive/25 bg-destructive/8 px-3 py-2 text-sm text-destructive">
                  发送失败：{sendError}
                </p>
              )}
              {/* 预算耗尽收口提示（run_finished status=budget_exhausted）：正常收口但
                  必须可见——没有它用户感知为"静默中断"，且不知道成果已保存、可继续 */}
              {state.runStatus === 'budget_exhausted' && (
                <div className="flex items-start gap-2 rounded-lg border border-[color:var(--semi-amber-1)] bg-[color:var(--semi-amber-0)] px-3.5 py-2.5 text-sm">
                  <CircleAlert className="mt-0.5 size-4 shrink-0 text-[color:var(--semi-amber-6)]" />
                  <div className="leading-6">
                    <span className="font-medium text-[color:var(--semi-amber-7)]">本轮对话预算耗尽</span>
                    <p className="text-muted-foreground mt-0.5 text-xs leading-5">
                      Agent 达到单次对话的最大轮次上限，已正常收口：已完成的需求条目等成果均已保存，
                      未完成的工作（如产物文档生成）在此中断。发送「继续」即可让 Agent 接着往下做。
                    </p>
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>

        {/* ── 输入区：devl prompt-bar 适配版 ── */}
        <div className="px-5 py-3">
          <div className="mx-auto w-full max-w-3xl">
            <PromptBar
              // running：禁输入 + 霓虹边框特效；waiting：静态等待图标、输入不锁
              //（纯文本答复是合法的 Resume 兜底通道）；busy 仅 HTTP 提交瞬间
              busy={sending}
              models={modelOptions}
              onSend={(text, modelId) => void handleSend(text, modelId)}
              placeholder="输入消息，Enter 发送，Shift+Enter 换行"
              prefill={promptPrefill}
              running={state.runStatus === 'running'}
              waiting={state.runStatus === 'waiting'}
            />
          </div>
        </div>
      </div>

      {/* 产物预览 SideSheet（80% 页宽，渲染分发按扩展名） */}
      <ArtifactPreviewSheet
        item={previewItem}
        onOpenChange={(v) => {
          if (!v) setPreviewItem(null)
        }}
        open={previewItem != null}
        projectId={props.selectedProjectId}
      />
    </SplitShell>
  )
}

/**
 * 消息行版式：用户发言为墨蓝块（右下角收口），agent 正文由 AgentTurns 套灰底
 * 气泡（左下角收口），system 居中灰字。
 */
function MessageRow({
  role,
  id,
  children,
}: {
  role: string
  /** 锚点 id（历史轮次定位用，可省） */
  id?: string
  children: React.ReactNode
}) {
  if (role === 'user') {
    return (
      <div id={id} className="flex justify-end">
        <div className="max-w-[85%] rounded-lg rounded-br-xs bg-primary px-3.5 py-2.5 text-sm leading-6 text-primary-foreground">
          {children}
        </div>
      </div>
    )
  }
  if (role === 'system') {
    return (
      <div id={id} className="text-center">
        <p className="mx-auto inline-block rounded-sm bg-muted px-2 py-1 text-xs text-muted-foreground">
          {children}
        </p>
      </div>
    )
  }
  return (
    <div id={id} className="flex justify-start">
      <div className="w-full min-w-0 space-y-4 text-sm leading-6.5">{children}</div>
    </div>
  )
}

/** 旧 answer 块消息（历史遗留）：只读折叠卡片，不复活作答入口（Q5 不回填问卷） */
function LegacyAnswerCard({ msg }: { msg: ChatOut }) {
  const answers = msg.content.flatMap((b) =>
    b.type === 'answer'
      ? b.answers.map((a) => ({ questionId: a.questionId, answer: a.answer }))
      : [],
  )
  const text = msg.content.find((b) => b.type === 'answer')?.text ?? ''
  return (
    <details className="w-full rounded-lg border border-dashed px-3 py-2 text-sm">
      <summary className="cursor-pointer text-muted-foreground text-xs">
        问卷答复（历史记录，共 {answers.length} 题）
      </summary>
      <div className="mt-2 space-y-1">
        {answers.map((a) => (
          <p key={a.questionId}>
            <span className="text-muted-foreground">{a.questionId}：</span>
            {a.answer}
          </p>
        ))}
        {text && (
          <p className="text-muted-foreground whitespace-pre-wrap">{text}</p>
        )}
      </div>
    </details>
  )
}
