//! 对话内产物提示卡：SSE artifact_updated(action=registered) 驱动（ADR-012）
//!
//! 同问卷占位条形态——整条可点 → 打开预览 Sheet。覆盖更新（action=overwritten）
//! 不出卡（静默刷新列表即可，"覆盖是正常动作"，ADR-012 心智）。

import { PackageIcon } from 'lucide-react'
import type { ArtifactItem } from '@/types'

export function ArtifactHintCard({
  item,
  onOpen,
}: {
  item: ArtifactItem
  onOpen: (item: ArtifactItem) => void
}) {
  return (
    <button
      className="flex w-full cursor-pointer items-center gap-2 rounded-lg border border-dashed border-primary/40 bg-primary/8 px-3.5 py-2.5 text-start text-sm transition-colors hover:bg-primary/12"
      onClick={() => onOpen(item)}
      type="button"
    >
      <PackageIcon className="size-4 shrink-0 text-primary" />
      <span className="shrink-0">
        Agent 已沉淀{item.typeLabel}《{item.fileName}》· baseline
        {item.baselineVersionNo}
      </span>
      <span className="ms-auto shrink-0 text-primary">点此查看</span>
    </button>
  )
}
