//! 新建项目对话框（共享组件）：App 侧栏与项目页共用一个实例
//!
//! name 必填 / description 可选 / 附件多选；受控 open，
//! 创建成功后清表单，选中与刷新由 onCreated 回调方决定。

import { useRef, useState } from 'react'
import { api } from '@/api'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import type { ProjectOut } from '@/types'

export interface CreateProjectDialogProps {
  open: boolean
  onOpenChange(open: boolean): void
  onCreated(p: ProjectOut): void
}

export function CreateProjectDialog(props: CreateProjectDialogProps) {
  const [name, setName] = useState('')
  const [description, setDescription] = useState('')
  const [files, setFiles] = useState<File[]>([])
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const fileRef = useRef<HTMLInputElement>(null)

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    if (!name.trim()) {
      setError('name 不能为空')
      return
    }
    setSubmitting(true)
    setError(null)
    try {
      const created = await api.createProject({
        name: name.trim(),
        description,
        attachments: files,
      })
      props.onCreated(created)
      // 清表单并收起对话框
      setName('')
      setDescription('')
      setFiles([])
      if (fileRef.current) fileRef.current.value = ''
      props.onOpenChange(false)
    } catch (err) {
      // 后端错误体（如 name 为空 400）原样展示
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setSubmitting(false)
    }
  }

  return (
    <Dialog open={props.open} onOpenChange={props.onOpenChange}>
      <DialogPopup>
        <DialogHeader>
          <DialogTitle>新建项目</DialogTitle>
          <DialogDescription>
            附件可为任意类型；解析失败的文件会在对话流中提示
          </DialogDescription>
        </DialogHeader>
        {/* header 在 form 外，panel+footer 包进 form 保持弹层布局 */}
        <form className="contents" onSubmit={(e) => void handleSubmit(e)}>
          <DialogPanel className="space-y-3">
            <div className="space-y-1.5">
              <Label htmlFor="project-name">名称（必填）</Label>
              <Input
                id="project-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="project-desc">描述（可选）</Label>
              <Textarea
                id="project-desc"
                value={description}
                onChange={(e) => setDescription(e.target.value)}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="project-files">附件（可多选）</Label>
              {/* 文件选择：coss Button 触发 + 原生 input 隐藏（文件选择器无法替代） */}
              <input
                aria-hidden
                className="sr-only"
                id="project-files"
                multiple
                ref={fileRef}
                tabIndex={-1}
                type="file"
                onChange={(e) => setFiles(Array.from(e.target.files ?? []))}
              />
              <div className="flex min-h-9 flex-wrap items-center gap-2 rounded-md border border-dashed px-2.5 py-1.5">
                <Button
                  size="xs"
                  variant="outline"
                  onClick={() => fileRef.current?.click()}
                  type="button"
                >
                  选择文件
                </Button>
                {files.length === 0 ? (
                  <span className="text-xs text-muted-foreground">
                    任意类型；解析失败会在对话流中提示
                  </span>
                ) : (
                  <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">
                    {files.map((f) => f.name).join('、')}
                  </span>
                )}
              </div>
            </div>
            {error && <p className="text-sm text-destructive">{error}</p>}
          </DialogPanel>
          <DialogFooter>
            <DialogClose render={<Button variant="ghost" type="button" />}>
              取消
            </DialogClose>
            <Button loading={submitting} type="submit">
              创建
            </Button>
          </DialogFooter>
        </form>
      </DialogPopup>
    </Dialog>
  )
}
