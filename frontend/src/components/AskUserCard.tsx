//! AskUserCard：ask_user 问答面板（独立于过程时间线渲染）
//!
//! 数据来源无关（运行时挂起 / 历史消息配对），只看 result 有无决定可交互性
//! （对齐 fac-ai-panel ask-user-card 的状态契约）：
//! - disabled = 有 result || !canAnswer || submitting（canAnswer 由页面判定：
//!   run 停在 waiting 且该调用是当前挂起项）
//! - 有 result → 历史态：回显选中项（选项高亮 / 自由输入回填），整体置灰
//! - 无 result && canAnswer → 可交互；提交瞬间置盖防重复（乐观锁），
//!   canAnswer 变化时复位锁（run 重新等待时可再答）

import { motion } from 'motion/react'
import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { Card } from '@/components/ui/card'
import { Textarea } from '@/components/ui/textarea'
import { cn } from '@/lib/utils'
import type { AnswerItem } from '@/types'

/** 问答面板视图模型（ChatPage 消息聚合产出） */
export interface AskCallView {
  toolUseId: string
  questions: {
    questionId: string
    text: string
    options?: string[]
    /** 多选题：可点选多个选项，并可与"其他…"自由输入组合提交 */
    multiSelect?: boolean
  }[]
  /** 配对 tool_result 内容：JSON [{questionId, answer}]；历史纯文本答复兜底展示 */
  result: string | null
}

export interface AskUserCardProps {
  call: AskCallView
  /** run 停在 waiting 且该调用是当前挂起项 */
  canAnswer: boolean
  /** (结构化答复, 可读文本) 上抛；页面经 sendChat(answers) 提交 */
  onSubmit(answers: AnswerItem[], readable: string): Promise<void>
}

/** 每题已选值（"__other__" = 自由输入哨兵） */
type AnswerMap = Record<string, string | undefined>

const spring = { type: 'spring', stiffness: 460, damping: 36 } as const
const press =
  'transition-[background-color,color,border-color,scale] duration-150 ease-out active:scale-[0.97]'

/** 选项 chip：圆角 chips（after 扩大点击热区） */
const chipCls = cn(
  'relative inline-flex h-7 cursor-pointer items-center rounded-full border px-2.5 text-xs outline-none after:absolute after:-inset-1 focus-visible:ring-2 focus-visible:ring-ring',
  press,
)

/** 解析历史结果为 questionId → answer（JSON 优先，纯文本兜底单题） */
function parseResult(result: string | null, questionIds: string[]): Record<string, string> {
  if (!result) return {}
  try {
    const parsed: unknown = JSON.parse(result)
    if (Array.isArray(parsed)) {
      return Object.fromEntries(
        parsed
          .filter(
            (a): a is { questionId: string; answer: string } =>
              !!a &&
              typeof a === 'object' &&
              typeof (a as { questionId?: unknown }).questionId === 'string' &&
              typeof (a as { answer?: unknown }).answer === 'string',
          )
          .map((a) => [a.questionId, a.answer]),
      )
    }
  } catch {
    // 非 JSON：历史纯文本答复
  }
  if (questionIds.length === 1) return { [questionIds[0]]: result }
  return {}
}

export default function AskUserCard({ call, canAnswer, onSubmit }: AskUserCardProps) {
  const questionIds = call.questions.map((q) => q.questionId)
  const resultAnswers = parseResult(call.result, questionIds)
  const hasResult = call.result != null && call.result.length > 0

  const [answers, setAnswers] = useState<AnswerMap>({})
  /** 多选题每题已选选项（不含"其他…"自由输入） */
  const [multiSelections, setMultiSelections] = useState<Record<string, string[]>>({})
  /** 多选题"其他…"展开状态 */
  const [otherOpen, setOtherOpen] = useState<Record<string, boolean>>({})
  const [freeText, setFreeText] = useState<Record<string, string>>({})
  const [submitting, setSubmitting] = useState(false)
  // 提交成功后的本地锁：不等 run 状态翻转立即置灰，防重复提交造成多次 Resume
  const [sent, setSent] = useState(false)

  // canAnswer 翻转（run 重新等待）时复位乐观锁（渲染期记录上一值的派生调整，
  // 避免 effect 内 setState）
  const [prevCanAnswer, setPrevCanAnswer] = useState(canAnswer)
  if (canAnswer !== prevCanAnswer) {
    setPrevCanAnswer(canAnswer)
    setSubmitting(false)
    setSent(false)
  }

  const disabled = hasResult || !canAnswer || submitting || sent

  // 每题生效答案：历史结果优先，否则取本地作答
  const resolved = (qid: string): string | undefined =>
    hasResult ? resultAnswers[qid] : answers[qid]

  /** 多选题生效状态：已选选项 + 其他自由输入（历史答复按"、"拆分回显） */
  const resolvedMulti = (
    q: { questionId: string; options?: string[] },
  ): { opts: string[]; extra: string } => {
    if (hasResult) {
      const parts = (resultAnswers[q.questionId] ?? '')
        .split('、')
        .map((s) => s.trim())
        .filter(Boolean)
      const opts = parts.filter((p) => q.options?.includes(p))
      const extra = parts.filter((p) => !q.options?.includes(p)).join('、')
      return { opts, extra }
    }
    return {
      opts: multiSelections[q.questionId] ?? [],
      extra: otherOpen[q.questionId] ? (freeText[q.questionId] ?? '').trim() : '',
    }
  }

  const answered = (qid: string): boolean => {
    const q = call.questions.find((x) => x.questionId === qid)
    if (q?.multiSelect) {
      const { opts, extra } = resolvedMulti(q)
      return opts.length > 0 || extra.length > 0
    }
    const v = resolved(qid)
    return v != null && v !== '__other__'
      ? v.length > 0
      : (freeText[qid] ?? '').trim().length > 0
  }
  const answeredCount = questionIds.filter(answered).length

  async function submit() {
    if (disabled) return
    const items: AnswerItem[] = []
    const lines: string[] = []
    for (const q of call.questions) {
      let value: string
      if (q.multiSelect) {
        const { opts, extra } = resolvedMulti(q)
        value = [...opts, ...(extra ? [extra] : [])].join('、')
      } else {
        const chosen = resolved(q.questionId)
        value =
          chosen === '__other__' ? (freeText[q.questionId] ?? '').trim() : (chosen ?? '').trim()
      }
      if (!value) continue // 未答题视为跳过
      items.push({ questionId: q.questionId, answer: value })
      lines.push(`${q.text}：${value}`)
    }
    if (items.length === 0) return
    setSubmitting(true)
    try {
      await onSubmit(items, lines.join('\n'))
      setSent(true)
    } finally {
      setSubmitting(false)
    }
  }

  const rawLegacy = hasResult && Object.keys(resultAnswers).length === 0

  return (
    <Card className={cn('w-full p-4', disabled && 'opacity-80')}>
      <div className="mb-3 flex items-center gap-2">
        <Badge variant={hasResult ? 'secondary' : 'warning'}>
          {hasResult ? '已回答' : canAnswer ? 'Agent 等待你的回答' : 'AI 提问'}
        </Badge>
        {call.questions.length > 1 && (
          <span className="text-muted-foreground text-xs tabular-nums">
            {answeredCount}/{call.questions.length} 已答
          </span>
        )}
      </div>

      <div className="space-y-4">
        {call.questions.map((q) => {
          const chosen = resolved(q.questionId)
          const m = q.multiSelect === true ? resolvedMulti(q) : null
          const isFree = m == null && (chosen === '__other__' || !q.options || q.options.length === 0)
          const freeValue =
            m != null
              ? (freeText[q.questionId] ?? '') || m.extra
              : chosen === '__other__'
                ? (freeText[q.questionId] ?? '')
                : (chosen ?? '')
          return (
            <div key={q.questionId} className="space-y-2">
              <p className="text-sm leading-6 font-medium">
                {q.text}
                {m != null && (
                  <span className="text-muted-foreground text-xs font-normal">（可多选）</span>
                )}
              </p>
              {q.options && q.options.length > 0 && (
                <div className="flex flex-wrap gap-1.5">
                  {q.options.map((opt) => {
                    const selected = m != null ? m.opts.includes(opt) : chosen === opt
                    return (
                      <button
                        key={opt}
                        type="button"
                        className={cn(
                          chipCls,
                          selected
                            ? 'border-transparent bg-primary font-medium text-primary-foreground'
                            : 'text-muted-foreground hover:border-foreground/30 hover:text-foreground',
                          disabled && 'pointer-events-none',
                        )}
                        disabled={disabled}
                        onClick={() =>
                          m != null
                            ? setMultiSelections((s) => {
                                const cur = s[q.questionId] ?? []
                                return {
                                  ...s,
                                  [q.questionId]: cur.includes(opt)
                                    ? cur.filter((o) => o !== opt)
                                    : [...cur, opt],
                                }
                              })
                            : setAnswers((a) => ({ ...a, [q.questionId]: opt }))
                        }
                      >
                        {opt}
                      </button>
                    )
                  })}
                  {/* 其他…：自由输入（多选题为可开关的组合项，历史自由输入回填时高亮） */}
                  <button
                    type="button"
                    className={cn(
                      chipCls,
                      m != null
                        ? m.extra !== '' || otherOpen[q.questionId]
                          ? 'border-transparent bg-primary font-medium text-primary-foreground'
                          : 'border-dashed text-muted-foreground hover:border-solid hover:border-foreground/30 hover:text-foreground'
                        : chosen !== undefined && chosen !== '__other__' && q.options.includes(chosen)
                          ? 'border-dashed text-muted-foreground'
                          : chosen === '__other__' || (chosen !== undefined && !q.options.includes(chosen))
                            ? 'border-transparent bg-primary font-medium text-primary-foreground'
                            : 'border-dashed text-muted-foreground hover:border-solid hover:border-foreground/30 hover:text-foreground',
                      disabled && 'pointer-events-none',
                    )}
                    disabled={disabled}
                    onClick={
                      m != null
                        ? () => {
                            const opening = !otherOpen[q.questionId]
                            setOtherOpen((o) => ({ ...o, [q.questionId]: opening }))
                            if (!opening) setFreeText((f) => ({ ...f, [q.questionId]: '' }))
                          }
                        : () => setAnswers((a) => ({ ...a, [q.questionId]: '__other__' }))
                    }
                  >
                    其他…
                  </button>
                </div>
              )}
              {/* 自由输入：无选项 / 选了其他 / 多选展开其他 / 历史自由输入回显 */}
              {(isFree ||
                chosen === '__other__' ||
                (m != null && (!q.options || q.options.length === 0)) ||
                (m != null && (otherOpen[q.questionId] || m.extra !== ''))) && (
                <Textarea
                  value={freeValue}
                  placeholder="自由输入答复…"
                  disabled={disabled}
                  onChange={(e) =>
                    setFreeText((f) => ({ ...f, [q.questionId]: e.target.value }))
                  }
                />
              )}
            </div>
          )
        })}
      </div>

      {/* 兼容历史纯文本答复：无法按题回显时整段展示 */}
      {rawLegacy && (
        <p className="mt-3 border-t pt-3 text-muted-foreground text-sm whitespace-pre-wrap">
          {call.result}
        </p>
      )}

      {/* 提交按钮：disabled 时隐藏（对齐 fac-ai-panel）；多题显示进度点 */}
      {!disabled && (
        <div className="mt-3 flex items-center gap-3 border-t border-warning/25 pt-3">
          {call.questions.length > 1 && (
            <>
              <div
                aria-label={`${answeredCount} of ${call.questions.length} answered`}
                className="flex items-center gap-1"
                role="img"
              >
                {call.questions.map((q) => (
                  <motion.span
                    animate={{ width: answered(q.questionId) ? 16 : 6 }}
                    className={cn(
                      'h-1.5 rounded-full transition-colors duration-300',
                      answered(q.questionId) ? 'bg-primary' : 'bg-muted-foreground/25',
                    )}
                    initial={false}
                    key={q.questionId}
                    transition={spring}
                  />
                ))}
              </div>
              <span className="text-muted-foreground text-xs tabular-nums">
                {answeredCount}/{call.questions.length}
              </span>
            </>
          )}
          <Button
            className="ms-auto"
            disabled={answeredCount === 0}
            loading={submitting}
            onClick={() => void submit()}
            size="sm"
          >
            提交答复
          </Button>
        </div>
      )}
    </Card>
  )
}
