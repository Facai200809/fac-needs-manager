//! 原型生成过程抽屉：batch=0 系统管线 run 的 Agent 运行过程可视化
//!
//! 渲染方案与对话页流式区同款（WorkingProcess 时间线 + 灰底气泡分轮正文）：
//! - 思考增量（active）+ 工具聚合标签行（done）进 WorkingProcess
//! - 已收口回合正文走 AgentTurns（分轮虚线 + Markdown），当前回合正文实时追加
//! - run 收口后 turns 保留回看，下轮 run_started 由 hook 清空
//!
//! Sheet 用 60vw：过程查看为主，右侧留视野感知原型页上下文。

import { useEffect, useRef } from 'react'
import { LoaderCircle } from 'lucide-react'
import { AgentTurns, type AgentTurnTexts } from '@/components/MessageBlocks'
import { ToolTagRow, type ToolTagCount } from '@/components/tool-call-tags'
import { WorkingProcess, type ProcessStep } from '@/components/working-process'
import { Badge } from '@/components/ui/badge'
import { Markdown } from '@/components/markdown'
import { Sheet, SheetContent, SheetHeader, SheetTitle } from '@/components/ui/sheet'
import type { PrototypePhase } from '@/hooks/usePrototypeStream'
import type { StreamTurn } from '@/hooks/useProjectStream'

/** 思考步骤标签：首个非空行截 80 字符（对话页同款） */
function thinkingLabel(text: string): string {
  const line = text
    .split('\n')
    .map((l) => l.trim())
    .find((l) => l.length > 0)
  if (!line) return '思考中…'
  return line.length > 80 ? `${line.slice(0, 80)}…` : line
}

/** 思考全文 detail：内容超长出滚动条时随增量保持贴底（对话页同款） */
function ThinkingDetail({ text }: { text: string }) {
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

const PHASE_BADGE: Record<PrototypePhase, { label: string; variant: 'info' | 'success' | 'destructive' | 'secondary' }> = {
  running: { label: '生成中', variant: 'info' },
  completed: { label: '已完成', variant: 'success' },
  failed: { label: '失败', variant: 'destructive' },
  budget_exhausted: { label: '预算耗尽', variant: 'secondary' },
  idle: { label: '空闲', variant: 'secondary' },
}

/** 原型生成过程抽屉（受控开关；过程数据来自 usePrototypeStream 的 batch=0 agent_delta 切片） */
export function PrototypeProcessSheet({
  open,
  onOpenChange,
  phase,
  turns,
  streamingText,
  streamingThinking,
}: {
  open: boolean
  onOpenChange: (v: boolean) => void
  phase: PrototypePhase
  turns: StreamTurn[]
  streamingText: string | null
  streamingThinking: string | null
}) {
  const scrollRef = useRef<HTMLDivElement | null>(null)

  // 自动滚底：过程内容增长时贴底（同对话页行为）
  useEffect(() => {
    const el = scrollRef.current
    if (el && open) el.scrollTop = el.scrollHeight
  }, [open, turns, streamingText, streamingThinking])

  const running = phase === 'running'
  const badge = PHASE_BADGE[phase]

  // 工具聚合（流里只有工具名，跨回合聚合计数；对话页同款）
  const toolCounts: ToolTagCount[] = []
  for (const t of turns) {
    for (const name of t.tools) {
      const g = toolCounts.find((x) => x.name === name)
      if (g) g.count += 1
      else toolCounts.push({ name, count: 1 })
    }
  }
  const processSteps: ProcessStep[] = [
    ...(streamingThinking != null && streamingThinking.trim().length > 0
      ? [
          {
            key: 'live-thinking',
            label: thinkingLabel(streamingThinking),
            state: 'active' as const,
            detail: <ThinkingDetail text={streamingThinking} />,
          },
        ]
      : []),
    ...(toolCounts.length > 0
      ? [
          {
            key: 'live-tools',
            label: '工具调用',
            state: 'done' as const,
            content: <ToolTagRow counts={toolCounts} />,
          },
        ]
      : []),
  ]

  // 已收口回合正文（与对话页 liveTurns 同构）
  const closedTurns: AgentTurnTexts[] = turns
    .map((t, i) => ({ turn: i + 1, texts: t.text.trim().length > 0 ? [t.text] : [] }))
    .filter((t) => t.texts.length > 0)

  const hasStreamingBody =
    streamingText != null && streamingText.trim().length > 0
  const isEmpty =
    processSteps.length === 0 && closedTurns.length === 0 && !hasStreamingBody

  return (
    <Sheet onOpenChange={onOpenChange} open={open}>
      <SheetContent
        className="flex w-[60vw] flex-col p-0 sm:max-w-[60vw]"
        showCloseButton
        side="right"
      >
        <SheetHeader className="border-b pb-3">
          <SheetTitle className="flex items-center gap-2 text-base font-semibold">
            原型生成过程
            <Badge size="sm" variant={badge.variant}>
              {badge.label}
            </Badge>
          </SheetTitle>
        </SheetHeader>
        <div ref={scrollRef} className="no-scrollbar min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto w-full max-w-3xl space-y-2 px-5 py-6">
            {isEmpty && (
              <div className="flex w-fit items-center gap-2 rounded-lg rounded-bl-xs bg-muted px-3.5 py-2.5 text-muted-foreground text-sm">
                {running && (
                  <LoaderCircle className="size-3.5 animate-spin motion-reduce:animate-none" />
                )}
                {running ? '正在思考…' : '本轮没有过程记录'}
              </div>
            )}
            {processSteps.length > 0 && (
              <WorkingProcess defaultOpen running={running} steps={processSteps} />
            )}
            {(closedTurns.length > 0 || hasStreamingBody) && (
              <div className="w-full rounded-lg rounded-bl-xs bg-muted px-3.5 py-2.5">
                {closedTurns.length > 0 && <AgentTurns turns={closedTurns} />}
                {hasStreamingBody && (
                  <>
                    <Markdown>{streamingText}</Markdown>
                    {running && (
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
        </div>
      </SheetContent>
    </Sheet>
  )
}
