//! AnsweredRoundCard：已提交问卷轮的只读回显卡片（印章风格）
//!
//! 答案唯一真源是问卷表（ADR-009），本卡片纯展示：题目按 sort_order 排列，
//! 每题右上角盖"已答/已跳过"静态印章（InkStamp），不提供任何作答控件——
//! 已提交轮不可再改（后端 submit 校验链 409 拦截），前端也不复活入口。

import { Badge } from '@/components/ui/badge'
import { Card } from '@/components/ui/card'
import { InkStamp } from '@/components/ink-stamp'
import type { QuestionnaireItem, QuestionnaireRound } from '@/types'
function formatTime(ms: number): string {
  return new Date(ms).toLocaleString('zh-CN', { hour12: false })
}

/** 单题印章题卡：问题 + 答案（跳过记"（用户跳过）"，与 tool_result 注入口径一致） */
function AnsweredItemCard({ item }: { item: QuestionnaireItem }) {
  const skipped = item.status === 'skipped'
  // 人话版优先（ADR-016），旧轮次/翻译回退轮 fallback 原版
  const shown = item.displayQuestion ?? item.question
  const answerShown = item.displayAnswer ?? item.answer
  return (
    <div className="relative rounded-lg border border-dashed border-muted-foreground/25 px-3 py-2.5">
      {/* 内容预留右侧印章位，避免紧凑卡片下文字与印痕重叠 */}
      <div className="space-y-1 pr-24">
        <p className="text-sm leading-6 font-medium">
          {shown}
          {item.multiSelect && (
            <span className="text-muted-foreground text-xs font-normal">（可多选）</span>
          )}
        </p>
        <p className="text-sm leading-6">
          {skipped ? (
            <span className="text-muted-foreground">（用户跳过）</span>
          ) : (
            <span className="text-foreground/85">{answerShown}</span>
          )}
        </p>
        {item.answerText && (
          <p className="text-muted-foreground text-xs leading-5 whitespace-pre-wrap">
            附言：{item.answerText}
          </p>
        )}
      </div>
      {/* 印章：完全收在虚线框内部，右侧垂直居中（列表静态呈现，不重放落章动画） */}
      <InkStamp
        animate={false}
        caption={
          item.answeredAt
            ? new Date(item.answeredAt).toLocaleString('zh-CN', {
                hour12: false,
                month: '2-digit',
                day: '2-digit',
                hour: '2-digit',
                minute: '2-digit',
              })
            : undefined
        }
        className="absolute top-1/2 right-4 origin-right -translate-y-1/2 scale-[0.58]"
        label={skipped ? '已跳过' : '已答'}
        rotate={skipped ? 8 : -8}
        stampKey={item.id}
        tone={skipped ? 'amber' : 'emerald'}
      />
    </div>
  )
}

/** 注脚文案：第x次对话（run 序号），第x轮（run 内轮次）；缺项静默省略 */
function footnote(convNo?: number, turn?: number): string | null {
  const parts: string[] = []
  if (convNo != null) parts.push(`第${convNo}次对话`)
  if (turn != null) parts.push(`第${turn}轮`)
  return parts.length > 0 ? parts.join('，') : null
}

export default function AnsweredRoundCard({
  round,
  convNo,
  turn,
}: {
  round: QuestionnaireRound
  /** 该问卷所属 run 在本项目中的序号（1 起） */
  convNo?: number
  /** 问卷所属的 run 内轮次 */
  turn?: number
}) {
  const foot = footnote(convNo, turn)
  return (
    <Card className="w-full p-4">
      <div className="mb-3 flex items-center gap-2">
        <Badge variant="secondary">已提交</Badge>
        <span className="text-muted-foreground text-xs tabular-nums">
          {round.progress.answered}/{round.progress.total} 已答
        </span>
        {round.submittedAt != null && (
          <span className="text-muted-foreground ms-auto text-xs">
            {formatTime(round.submittedAt)}
          </span>
        )}
      </div>
      <div className="space-y-3">
        {round.items.map((item) => (
          <AnsweredItemCard item={item} key={item.id} />
        ))}
      </div>
      {foot && (
        <p className="text-muted-foreground mt-3 border-t pt-2.5 text-xs tabular-nums">{foot}</p>
      )}
    </Card>
  )
}
