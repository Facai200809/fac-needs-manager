//! 项目管理页：设置分栏下的项目 CRUD（grid 卡片版式，与 LLM 配置页同款）
//!
//! - 项目列表状态统一由 App 壳持有（经 Outlet context 注入），本页不持有副本
//! - 新建复用 CreateProjectDialog（含附件上传），创建后仅刷新不跳转
//! - 编辑走 ModelForm（名称/描述），删除走 ConfirmDelete 二次确认（软删除）

import { useEffect, useState } from 'react'
import { Plus } from 'lucide-react'
import { useOutletContext } from 'react-router-dom'
import { api } from '@/api'
import { ConfirmDelete } from '@/components/ConfirmDeleteDialog'
import { CreateProjectDialog } from '@/components/CreateProjectDialog'
import { ModelForm } from '@/components/ModelForm'
import FullPage from '@/components/FullPage'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import type { OutletCtx } from '@/components/AppLayout'
import type { ProjectOut } from '@/types'

/** 毫秒时间戳 → 短日期 */
const fmtDate = (ms: number) => new Date(ms).toLocaleDateString('zh-CN')

export default function ProjectsPage() {
  const { projects, refreshProjects } = useOutletContext<OutletCtx>()
  const [createOpen, setCreateOpen] = useState(false)
  const [editTarget, setEditTarget] = useState<ProjectOut | null>(null)

  useEffect(() => {
    // 首次进入兜底刷新（App 壳挂载时已拉过一次，这里保证从其他页回来也是最新）
    refreshProjects()
    // eslint 不感知 refreshProjects 引用稳定性，仅在挂载时执行一次
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  return (
    <FullPage>
      <div className="h-full w-full overflow-y-auto px-6 py-8">
        {/* 页题 + 新建 */}
        <div className="flex items-start justify-between">
          <div>
            <h2 className="font-heading text-xl font-bold">项目管理</h2>
            <p className="mt-1 text-sm text-muted-foreground">
              项目是对话、需求与基线的根聚合；删除为软删除，历史数据保留。
            </p>
          </div>
          <Button
            size="icon"
            variant="outline"
            aria-label="新建项目"
            onClick={() => setCreateOpen(true)}
          >
            <Plus />
          </Button>
        </div>

        {/* ── 项目 grid 卡片 ── */}
        <div className="mt-6 grid grid-cols-[repeat(auto-fill,minmax(320px,1fr))] gap-4">
          {projects.length === 0 && (
            <button
              type="button"
              onClick={() => setCreateOpen(true)}
              className="flex h-36 w-full items-center justify-center rounded-xl border border-dashed text-sm text-muted-foreground hover:bg-muted/40"
            >
              还没有项目，点此创建第一个
            </button>
          )}
          {projects.map((p) => (
            <Card key={p.id} className="p-5">
              <div className="flex items-start justify-between gap-2">
                <p className="min-w-0 truncate font-medium">{p.name}</p>
                <Badge variant="outline" className="shrink-0 text-[10px]">
                  {fmtDate(p.createdAt)}
                </Badge>
              </div>
              <p className="mt-1.5 line-clamp-2 min-h-8 text-xs text-muted-foreground">
                {p.description || '暂无描述'}
              </p>
              <div className="mt-3 flex justify-end gap-1">
                <Button size="xs" variant="ghost" onClick={() => setEditTarget(p)}>
                  编辑
                </Button>
                <ConfirmDelete
                  label={`删除项目 ${p.name}（对话、需求等历史将不再可见）`}
                  onDelete={() => api.deleteProject(p.id).then(refreshProjects)}
                />
              </div>
            </Card>
          ))}
        </div>
      </div>

      <CreateProjectDialog
        open={createOpen}
        onOpenChange={setCreateOpen}
        onCreated={() => refreshProjects()}
      />
      {editTarget && (
        <EditProjectDialog
          project={editTarget}
          onClose={() => setEditTarget(null)}
          onSaved={() => {
            setEditTarget(null)
            refreshProjects()
          }}
        />
      )}
    </FullPage>
  )
}

// ── 编辑模态框（改名 / 改描述） ──

function EditProjectDialog({
  project,
  onClose,
  onSaved,
}: {
  project: ProjectOut
  onClose(): void
  onSaved(): void
}) {
  const [name, setName] = useState(project.name)
  const [description, setDescription] = useState(project.description)

  async function handleSave() {
    if (!name.trim()) throw new Error('name 不能为空')
    await api.updateProject(project.id, { name: name.trim(), description })
    onSaved()
  }

  return (
    <ModelForm
      open
      onOpenChange={(o) => !o && onClose()}
      title={`编辑项目 · ${project.name}`}
      submitLabel="保存"
      onSubmit={handleSave}
      fields={[
        {
          key: 'project-name',
          type: 'text',
          label: '名称（必填）',
          value: name,
          onChange: setName,
        },
        {
          key: 'project-desc',
          type: 'textarea',
          label: '描述（可选）',
          value: description,
          onChange: setDescription,
        },
      ]}
    />
  )
}
