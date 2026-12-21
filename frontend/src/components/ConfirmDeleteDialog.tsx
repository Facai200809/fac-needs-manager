//! 通用删除确认：文字「删除」按钮 + AlertDialog 二次确认（红字风格）
//!
//! onDelete 抛错展示在确认框内；成功后自动收起。

import { useState } from 'react'
import {
  AlertDialog,
  AlertDialogClose,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogPopup,
  AlertDialogTitle,
  AlertDialogTrigger,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'

export function ConfirmDelete({
  label,
  onDelete,
}: {
  /** 确认文案：描述将删除的对象与后果 */
  label: string
  onDelete(): Promise<unknown>
}) {
  const [open, setOpen] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  return (
    <AlertDialog
      open={open}
      onOpenChange={(o) => {
        setOpen(o)
        if (!o) setError(null)
      }}
    >
      <AlertDialogTrigger
        render={
          <Button
            size="xs"
            variant="ghost"
            aria-label={label}
            className="text-destructive hover:bg-destructive/8 hover:text-destructive"
          />
        }
      >
        删除
      </AlertDialogTrigger>
      <AlertDialogPopup className="max-w-sm">
        <AlertDialogHeader>
          <AlertDialogTitle className="text-lg">确认删除？</AlertDialogTitle>
          <AlertDialogDescription>
            {label}；删除后需重新登记才能恢复使用。
          </AlertDialogDescription>
          {error && <p className="text-sm text-destructive">{error}</p>}
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogClose render={<Button size="sm" variant="outline" />}>
            取消
          </AlertDialogClose>
          <Button
            size="sm"
            variant="destructive"
            loading={busy}
            onClick={() => {
              setBusy(true)
              onDelete()
                .then(() => setOpen(false))
                .catch((e) => setError(e instanceof Error ? e.message : String(e)))
                .finally(() => setBusy(false))
            }}
          >
            删除
          </Button>
        </AlertDialogFooter>
      </AlertDialogPopup>
    </AlertDialog>
  )
}
