//! ProjectOverview：aside 概览卡（顶栏下拉选中项目的联动面板）
//!
//! 内容：项目名/描述/建档信息 + 需求五阶段统计（点击跳看板）+ 最新基线。
//! 数据按 selectedProjectId 惰性拉取（listRequirements / listBaselines），
//! 切项目即刷新；失败静默（概览是辅助视图，报错交给看板页）。

import { useEffect, useState } from 'react'
import { api } from '@/api'
import { cn } from '@/lib/utils'
import type { BaselineOut, ProjectOut, RequirementOut } from '@/types'

export interface ProjectOverviewProps {
  project: ProjectOut | null
  /** 点击阶段/基线行时，请 App 切到需求看板 */
  onGoRequirements(): void
}

/** 阶段统计行圆点（coss 标准语义色，与看板列头一致；ADR-004 修订三态） */
const STAGES = [
  { key: 'drafted', label: '待确认', dot: 'bg-info' },
  { key: 'confirmed', label: '已确认', dot: 'bg-success' },
  { key: 'baselined', label: '已归档', dot: 'bg-muted-foreground' },
] as const

export default function ProjectOverview({
  project,
  onGoRequirements,
}: ProjectOverviewProps) {
  const [requirements, setRequirements] = useState<RequirementOut[]>([])
  const [baselines, setBaselines] = useState<BaselineOut[]>([])
  const pid = project?.id ?? null

  useEffect(() => {
    if (pid == null) {
      setRequirements([])
      setBaselines([])
      return
    }
    Promise.all([
      api.listRequirements(pid).catch(() => null),
      api.listBaselines(pid).catch(() => null),
    ]).then(([reqs, bls]) => {
      if (reqs) setRequirements(reqs)
      if (bls) setBaselines(bls)
    })
  }, [pid])

  if (project == null) {
    return (
      <div className="flex min-h-0 flex-1 flex-col">
        <div className="flex min-h-0 flex-1 items-center justify-center px-6 text-center">
          <p className="text-sm leading-6 text-muted-foreground">
            在顶栏选择或新建项目，
            <br />
            这里会显示它的概览。
          </p>
        </div>
        <FootNote />
      </div>
    )
  }

  const latestBaseline = baselines[0] // 后端按 versionNo 降序返回

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {/* ── 项目头 ── */}
      <div className="border-b px-4 pt-3.5 pb-3">
        <p className="truncate font-heading text-[15px] font-bold" title={project.name}>
          {project.name}
        </p>
        {project.description && (
          <p className="mt-1 line-clamp-2 text-xs leading-4.5 text-muted-foreground">
            {project.description}
          </p>
        )}
        <p className="mt-1.5 font-mono text-[10.5px] text-muted-foreground/70">
          #{project.id}
          <span aria-hidden className="mx-1.5 opacity-40">/</span>
          建于 {new Date(project.createdAt).toLocaleDateString('zh-CN')}
        </p>
      </div>

      {/* ── 需求阶段统计 ── */}
      <div className="min-h-0 flex-1 overflow-y-auto px-2 py-3">
        <p className="px-2 pb-1 text-[11px] text-muted-foreground">需求阶段</p>
        <ul>
          {STAGES.map(({ key, label, dot }) => {
            const count = requirements.filter((r) => r.status === key).length
            return (
              <li key={key}>
                <button
                  className="flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-[13px] outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
                  onClick={onGoRequirements}
                  type="button"
                >
                  <span aria-hidden className={cn('size-2 shrink-0 rounded-full', dot)} />
                  <span className="flex-1 text-start">{label}</span>
                  <span className="font-mono text-xs text-muted-foreground tabular-nums">
                    {count}
                  </span>
                </button>
              </li>
            )
          })}
        </ul>

        <p className="px-2 pt-3 pb-1 text-[11px] text-muted-foreground">最新基线</p>
        {latestBaseline ? (
          <button
            className="flex w-full cursor-pointer items-baseline gap-2 rounded-md px-2 py-1.5 outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
            onClick={onGoRequirements}
            type="button"
          >
            <span className="font-heading text-sm font-bold tabular-nums">
              v{latestBaseline.versionNo}
            </span>
            <span className="font-mono text-[10.5px] text-muted-foreground">
              {new Date(latestBaseline.createdAt).toLocaleDateString('zh-CN')}
            </span>
          </button>
        ) : (
          <p className="px-2 py-1.5 text-xs leading-5 text-muted-foreground/80">
            暂无；对话中确认基线后出现
          </p>
        )}
      </div>

      <FootNote />
    </div>
  )
}

/** 底注：状态通道的领域约束说明 */
function FootNote() {
  return (
    <div className="border-t px-4 py-2.5">
      <p className="text-[11px] leading-4.5 text-muted-foreground/70">
        确认/回退/废弃在看板抽屉操作，
        <br />
        内容变更经 Agent 对话。
      </p>
    </div>
  )
}
