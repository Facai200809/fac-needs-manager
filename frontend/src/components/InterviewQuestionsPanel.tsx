//! InterviewQuestionsPanel：访谈题卡列表（ADR-018 决策 5 单通道修订）
//!
//! 数据源 useInterviewQuestions：GET 单真源（SSE 信号只触发重拉）。
//! 卡片复用问卷页签的印章风格（Card + Badge + InkStamp）：待问卡正常呈现，
//! 已答卡盖「已回答」静态印章（answered 为表内真实状态，前端零推导逻辑）。
//! 未闭合 ask 卡带「回复」按钮：预填对话输入框，用户补文案后经对话轮闭合。

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { InkStamp } from '@/components/ink-stamp'
import { useInterviewQuestions } from '@/hooks/useInterviewQuestions'
import type { QuestionCardDto } from '@/types'

/** 状态徽标文案与配色（answered 态不进徽标映射：已答卡由印章表达，兜底归 ask） */
const STATUS_META: Record<QuestionCardDto['status'], { label: string; variant: 'default' | 'info' | 'secondary' }> = {
  ask: { label: '提问', variant: 'default' },
  listen: { label: '倾听', variant: 'secondary' },
  wrap_up: { label: '收尾', variant: 'info' },
  answered: { label: '提问', variant: 'default' },
}

function formatTime(ms: number): string {
  return new Date(ms).toLocaleString('zh-CN', {
    hour12: false,
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  })
}

function QuestionCardItem({
  card,
  onReply,
}: {
  card: QuestionCardDto
  onReply(cardId: number): void
}) {
  const meta = STATUS_META[card.status] ?? STATUS_META.ask
  const listenEmpty = card.status === 'listen' && card.main.trim().length === 0
  // 未闭合 ask 卡（answered=false 且 status=ask）可人工回复补答；
  // wrap_up/listen 卡不渲染按钮
  const replyable = card.status === 'ask' && !card.answered
  return (
    <Card className="relative w-full p-4">
      <div className="mb-2 flex items-center gap-2">
        <Badge variant={meta.variant}>{meta.label}</Badge>
        <span className="text-muted-foreground ms-auto text-xs tabular-nums">
          {formatTime(card.createdAt)}
        </span>
      </div>
      {listenEmpty ? (
        <p className="text-foreground/85 text-sm leading-6">
          本轮没有新问题，继续倾听客户讲述即可
        </p>
      ) : (
        <div className="space-y-2 pr-20">
          <p className="text-sm leading-6 font-medium">{card.main}</p>
          {card.followUps.length > 0 && (
            <div className="space-y-1">
              {card.followUps.map((f, i) => (
                <p className="text-muted-foreground text-xs leading-5" key={i}>
                  备用问法：{f}
                </p>
              ))}
            </div>
          )}
        </div>
      )}
      {/* 已答印章：收在卡片内部右侧（与问卷页签印章风格一致），wrap_up 恒不盖 */}
      {card.answered && (
        <InkStamp
          animate={false}
          className="absolute top-1/2 right-4 origin-right -translate-y-1/2 scale-[0.58]"
          label="已回答"
          rotate={-8}
          stampKey={card.cardId}
          tone="emerald"
        />
      )}
      {/* 人工回复补答入口：卡片操作区右下，与印章热区不冲突 */}
      {replyable && (
        <div className="mt-2 flex justify-end">
          <Button
            onClick={() => onReply(card.cardId)}
            size="sm"
            variant="outline"
          >
            回复
          </Button>
        </div>
      )}
    </Card>
  )
}

export default function InterviewQuestionsPanel({
  projectId,
  onReply,
}: {
  projectId: number
  onReply(cardId: number): void
}) {
  const { cards, hasMore, loadMore } = useInterviewQuestions(projectId)
  if (cards.length === 0) {
    return (
      <p className="py-6 text-center text-muted-foreground text-xs leading-5">
        访谈提词卡会随访谈进行出现在这里
      </p>
    )
  }
  return (
    <div className="space-y-4 p-3">
      {cards.map((card) => (
        <QuestionCardItem card={card} key={card.cardId} onReply={onReply} />
      ))}
      {hasMore && (
        <div className="text-center">
          <button
            className="text-muted-foreground hover:text-foreground text-xs"
            onClick={loadMore}
            type="button"
          >
            加载更早的题卡
          </button>
        </div>
      )}
    </div>
  )
}
