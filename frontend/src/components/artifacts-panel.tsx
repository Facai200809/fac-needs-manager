//! 产物面板：按类型手风琴分组 + 产物卡片（ADR-012）
//!
//! - Accordion（ui/accordion 既有件）：默认全展开（类型 ≤5 组，首屏即见沉淀了什么），
//!   组间按类型枚举顺序固定（认知稳定不跳动），组内 updated_at 降序
//! - 卡片视觉规格参考 fac-ai-panel artifact-renderer：v{n} 版本 tag / 文件名 /
//!   baseline{n} 徽标 / 相对时间；点击整卡 → onPreview（ChatPage 接预览 Sheet）

import { useMemo } from 'react'
import {
  BadgeCheckIcon,
  BookOpenIcon,
  FileCodeIcon,
  FileTextIcon,
  ListChecksIcon,
} from 'lucide-react'
import {
  Accordion,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
} from '@/components/ui/accordion'
import { Badge } from '@/components/ui/badge'
import { cn } from '@/lib/utils'
import type { ArtifactItem } from '@/types'

/** 类型图标映射（单点维护，lucide） */
const TYPE_ICONS: Record<string, typeof FileTextIcon> = {
  srs: FileTextIcon,
  prd: FileCodeIcon,
  user_story: BookOpenIcon,
  use_case_set: ListChecksIcon,
  acceptance: BadgeCheckIcon,
}

/** 组间固定顺序（类型枚举顺序，未列出的类型排最后） */
const TYPE_ORDER = ['srs', 'prd', 'user_story', 'use_case_set', 'acceptance']

/** 简洁相对时间（卡片时间戳展示用） */
function relativeTime(ts: number): string {
  const diff = Date.now() - ts
  if (diff < 60_000) return '刚刚'
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)} 分钟前`
  if (diff < 86_400_000) return `${Math.floor(diff / 3_600_000)} 小时前`
  return new Date(ts).toLocaleDateString('zh-CN', { month: 'numeric', day: 'numeric' })
}

/** 按类型分组（组间枚举顺序固定，组内 updatedAt 降序） */
function groupByType(items: ArtifactItem[]): {
  type: string
  label: string
  items: ArtifactItem[]
}[] {
  const groups = new Map<string, ArtifactItem[]>()
  for (const it of items) {
    const g = groups.get(it.artifactType)
    if (g) g.push(it)
    else groups.set(it.artifactType, [it])
  }
  const types = [...groups.keys()].sort((a, b) => {
    const ia = TYPE_ORDER.indexOf(a)
    const ib = TYPE_ORDER.indexOf(b)
    return (ia === -1 ? TYPE_ORDER.length : ia) - (ib === -1 ? TYPE_ORDER.length : ib)
  })
  return types.map((type) => {
    const list = groups.get(type)!
    return {
      type,
      label: list[0]?.typeLabel ?? type,
      items: [...list].sort((a, b) => b.updatedAt - a.updatedAt),
    }
  })
}

/** 按类型分组 + 手风琴；Trigger = 类型图标 + typeLabel + 计数徽标 */
export function ArtifactsPanel({
  items,
  onPreview,
}: {
  items: ArtifactItem[]
  onPreview: (item: ArtifactItem) => void
}) {
  const groups = useMemo(() => groupByType(items), [items])

  if (items.length === 0) {
    return (
      <p className="py-6 text-center text-muted-foreground text-xs leading-5">
        Agent 产出的需求条目与文档产物会显示在这里
      </p>
    )
  }

  return (
    <Accordion className="px-3 pb-3" defaultValue={groups.map((g) => g.type)} multiple>
      {groups.map((g) => {
        const Icon = TYPE_ICONS[g.type] ?? FileTextIcon
        return (
          <AccordionItem key={g.type} value={g.type}>
            <AccordionTrigger className="items-center py-2.5">
              <span className="flex items-center gap-2">
                <Icon className="size-4 text-muted-foreground" />
                {g.label}
                <Badge size="sm" variant="secondary">
                  {g.items.length}
                </Badge>
              </span>
            </AccordionTrigger>
            <AccordionContent className="pb-2">
              <div className="space-y-1.5">
                {g.items.map((it) => (
                  <ArtifactCard item={it} key={it.id} onPreview={() => onPreview(it)} />
                ))}
              </div>
            </AccordionContent>
          </AccordionItem>
        )
      })}
    </Accordion>
  )
}

/** Semi 色卡名集合（--semi-{name}-0/-6 变量在 index.css 单点定义；剔除 grey 灰调） */
const SEMI_TAG_COLORS = [
  'red',
  'pink',
  'purple',
  'violet',
  'indigo',
  'blue',
  'light-blue',
  'cyan',
  'teal',
  'green',
  'light-green',
  'lime',
  'yellow',
  'amber',
  'orange',
  'ai-purple',
] as const

/** v{n} tag 取色：version_no % 色卡数轮转——所有 v1 同色、所有 v2 同色，跨版本色相散开 */
function tagColorOf(versionNo: number): { bg: string; fg: string } {
  const name = SEMI_TAG_COLORS[versionNo % SEMI_TAG_COLORS.length]
  return { bg: `var(--semi-${name}-0)`, fg: `var(--semi-${name}-6)` }
}

/** 产物卡片：v{n} 版本 tag | fileName | baseline{n} 徽标 | 相对时间；点击整卡 → 预览 */
function ArtifactCard({
  item,
  onPreview,
}: {
  item: ArtifactItem
  onPreview: () => void
}) {
  const { bg, fg } = tagColorOf(item.baselineVersionNo)
  return (
    <button
      className={cn(
        'group flex w-full cursor-pointer items-center gap-2.5 rounded-lg border border-transparent px-2.5 py-2 text-left text-sm outline-none transition-colors',
        'hover:border-border hover:bg-accent/60 focus-visible:ring-2 focus-visible:ring-ring',
      )}
      onClick={onPreview}
      type="button"
    >
      <span
        className="flex shrink-0 items-center justify-center rounded-md px-1.5 py-0.5 font-mono font-medium text-[10.5px] tabular-nums"
        style={{ backgroundColor: bg, color: fg }}
      >
        v{item.baselineVersionNo}
      </span>
      <span className="min-w-0 flex-1 truncate">{item.fileName}</span>
      <Badge size="sm" variant="info">
        baseline{item.baselineVersionNo}
      </Badge>
      <span className="shrink-0 text-muted-foreground text-xs tabular-nums">
        {relativeTime(item.updatedAt)}
      </span>
    </button>
  )
}
