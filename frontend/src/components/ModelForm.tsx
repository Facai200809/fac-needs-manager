//! 通用模态框表单组件（ModelForm）：统一弹层布局与表单样式，对齐新建项目表单
//!
//! - fields 声明式字段配置，容器 grid-cols-2，colSpan 控制占列（默认整行）
//! - 提交走 async onSubmit：loading 与错误展示由组件托管，抛 Error 即显示为表单错误
//! - 提交成功自动关闭；表单字段状态由调用方持有（受控）
//! - type=custom 用于探测区、文件选择区等无法标准化的自定义块

import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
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
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Textarea } from '@/components/ui/textarea'

export interface ModelFormFieldOption {
  value: string
  label: string
}

export type ModelFormField =
  | {
      key: string
      type: 'text' | 'password' | 'textarea'
      label?: string
      /** 占列数：容器 grid-cols-2，默认 2 整行 */
      colSpan?: 1 | 2
      value: string
      onChange(value: string): void
      placeholder?: string
      disabled?: boolean
      /** 等宽小字样式（模型名、URL 等技术值） */
      mono?: boolean
      autoComplete?: string
    }
  | {
      key: string
      type: 'select'
      label?: string
      colSpan?: 1 | 2
      value: string | null
      onChange(value: string): void
      options: ModelFormFieldOption[]
      /** options 为空时展示的占位说明 */
      emptyHint?: string
    }
  | {
      key: string
      type: 'checkbox'
      /** 勾选文案 */
      label: string
      colSpan?: 1 | 2
      checked: boolean
      onCheckedChange(checked: boolean): void
    }
  | {
      key: string
      type: 'custom'
      render(): React.ReactNode
    }

export interface ModelFormProps {
  open: boolean
  onOpenChange(open: boolean): void
  title: React.ReactNode
  description?: React.ReactNode
  fields: ModelFormField[]
  submitLabel: React.ReactNode
  submitDisabled?: boolean
  /** 弹层宽度，默认 max-w-lg */
  maxWidth?: string
  /** 抛出 Error 即展示为表单错误；成功返回后组件自动关闭 */
  onSubmit(): Promise<void>
}

export function ModelForm(props: ModelFormProps) {
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState<string | null>(null)

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    setSubmitting(true)
    setError(null)
    try {
      await props.onSubmit()
      props.onOpenChange(false)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setSubmitting(false)
    }
  }

  return (
    <Dialog open={props.open} onOpenChange={props.onOpenChange}>
      <DialogPopup className={props.maxWidth ?? 'max-w-lg'}>
        <DialogHeader>
          <DialogTitle>{props.title}</DialogTitle>
          {props.description && (
            <DialogDescription>{props.description}</DialogDescription>
          )}
        </DialogHeader>
        {/* header 在 form 外，panel+footer 包进 form 保持弹层布局 */}
        <form className="contents" onSubmit={(e) => void handleSubmit(e)}>
          <DialogPanel className="space-y-3">
            <div className="grid grid-cols-2 gap-3">
              {props.fields.map((field) => (
                <FieldRow key={field.key} field={field} />
              ))}
            </div>
            {error && <p className="text-sm text-destructive">{error}</p>}
          </DialogPanel>
          <DialogFooter>
            <DialogClose render={<Button variant="ghost" type="button" />}>
              取消
            </DialogClose>
            <Button disabled={props.submitDisabled} loading={submitting} type="submit">
              {props.submitLabel}
            </Button>
          </DialogFooter>
        </form>
      </DialogPopup>
    </Dialog>
  )
}

/** 单个字段行：custom/checkbox 整行渲染，其余为 Label+控件 组合 */
function FieldRow({ field }: { field: ModelFormField }) {
  if (field.type === 'custom') {
    return <div className="col-span-2">{field.render()}</div>
  }
  if (field.type === 'checkbox') {
    return (
      <label
        className={
          (field.colSpan === 1 ? 'col-span-1' : 'col-span-2') +
          ' flex cursor-pointer items-center gap-1.5 text-sm'
        }
      >
        <Checkbox
          checked={field.checked}
          onCheckedChange={(c) => field.onCheckedChange(c === true)}
        />
        {field.label}
      </label>
    )
  }
  const span = field.colSpan === 1 ? 'col-span-1' : 'col-span-2'
  return (
    <div className={`${span} space-y-1.5`}>
      {field.label && <Label htmlFor={field.key}>{field.label}</Label>}
      {field.type === 'select' ? (
        field.options.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            {field.emptyHint ?? '暂无可选项'}
          </p>
        ) : (
          <Select
            items={field.options}
            value={field.value}
            onValueChange={(v) => field.onChange((v as string) ?? '')}
          >
            <SelectTrigger className="w-full">
              <SelectValue placeholder="请选择" />
            </SelectTrigger>
            <SelectPopup>
              {field.options.map((o) => (
                <SelectItem key={o.value} value={o.value}>
                  {o.label}
                </SelectItem>
              ))}
            </SelectPopup>
          </Select>
        )
      ) : field.type === 'textarea' ? (
        <Textarea
          id={field.key}
          value={field.value}
          onChange={(e) => field.onChange(e.target.value)}
        />
      ) : (
        <Input
          autoComplete={field.autoComplete}
          className={field.mono ? 'font-mono text-xs' : undefined}
          disabled={field.disabled}
          id={field.key}
          placeholder={field.placeholder}
          type={field.type === 'password' ? 'password' : undefined}
          value={field.value}
          onChange={(e) => field.onChange(e.target.value)}
        />
      )}
    </div>
  )
}
