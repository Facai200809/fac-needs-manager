//! 需求跳转提示卡：SSE requirement_updated 驱动的确认引导（ADR-004 修订）
//!
//! 与 ArtifactHintCard 同形态——整条可点跳转；预留废弃/回退跳转位
//! （本期"冲突跳转废弃/回退"不做，props 形状先定，后续补逻辑不动组件签名）。

import { CircleCheckIcon, RotateCcwIcon, XCircleIcon } from 'lucide-react'

export interface RequirementHintCardProps {
  /** 引导文案（如 "条目《xxx》问卷答案已齐，建议确认"） */
  text: string
  /** 动作按钮文案（如 "点击前往确认"） */
  actionLabel: string
  /** 主动作（跳转看板并打开对应条目抽屉） */
  onAction: () => void
  /** 预留位：点击前往废弃 */
  onRetire?: () => void
  /** 预留位：点击前往回退 */
  onRollback?: () => void
}

export function RequirementHintCard({
  text,
  actionLabel,
  onAction,
  onRetire,
  onRollback,
}: RequirementHintCardProps) {
  return (
    <div className="flex w-full items-center gap-2 rounded-lg border border-dashed border-primary/40 bg-primary/8 px-3.5 py-2.5 text-sm transition-colors hover:bg-primary/12">
      <button
        className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-start"
        onClick={onAction}
        type="button"
      >
        <CircleCheckIcon className="size-4 shrink-0 text-primary" />
        <span className="min-w-0 truncate">{text}</span>
        <span className="ms-auto shrink-0 text-primary">{actionLabel}</span>
      </button>
      {/* 预留动作位：传入回调才渲染（本期不传） */}
      {(onRetire != null || onRollback != null) && (
        <span className="flex shrink-0 items-center gap-1">
          {onRollback != null && (
            <button
              aria-label="点击前往回退"
              className="cursor-pointer rounded-md p-1 text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
              onClick={onRollback}
              type="button"
            >
              <RotateCcwIcon className="size-3.5" />
            </button>
          )}
          {onRetire != null && (
            <button
              aria-label="点击前往废弃"
              className="cursor-pointer rounded-md p-1 text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
              onClick={onRetire}
              type="button"
            >
              <XCircleIcon className="size-3.5" />
            </button>
          )}
        </span>
      )}
    </div>
  )
}
