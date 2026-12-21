//! SideSheet 产物预览：80% 页宽抽屉，渲染分发按扩展名（ADR-012）
//!
//! - md / txt → 既有 markdown.tsx 渲染（复用优先，不移植 fac-ai-panel 的 JitViewer）
//! - docx / pdf / xlsx / xlsm / csv → jit-viewer（移植自 fac-ai-panel，React.lazy 按需加载）
//! - pptx → pptx-wasm 渲染器（jit-viewer 内嵌解析器对部分 PPTX 黑屏，见移植件注释）
//! - 其他 → "暂不支持预览，可下载查看" 兜底（下载链 = 同一 file 接口）
//! - 下载入口常驻头部：任何类型都能下载（file 接口恒 inline，故走 blob + a[download]）
//!
//! Sheet 用 80vw 而非 80% 容器宽：抽屉覆盖整页（含左侧栏）才有"沉浸预览"感；
//! max-w-none 抵消 Sheet 默认 sm:max-w 约束。

import { lazy, Suspense, useEffect, useMemo, useState } from 'react'
import { DownloadIcon, FileTextIcon } from 'lucide-react'
import { api } from '@/api'
import { Markdown } from '@/components/markdown'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Sheet, SheetContent, SheetHeader, SheetTitle } from '@/components/ui/sheet'
import type { ArtifactItem } from '@/types'

// 懒加载：chunk 在首次打开产物预览时才下载，
// 从首屏剥离 three/pdfjs/dxf-viewer（jit-viewer）与 pptx-wasm（WASM 运行时）
const JitPreviewViewer = lazy(() => import('@/components/preview/JitPreviewViewer'))
const PptxPreviewViewer = lazy(() => import('@/components/preview/PptxPreviewViewer'))

const Spinner = () => (
  <div className="flex h-full items-center justify-center text-muted-foreground text-sm">
    加载预览中…
  </div>
)

/** 保存文件名：登记名 file_name 是展示标题（md 取文档标题、不带扩展名），
 *  扩展名真源在 relativePath——只落 file_name 会得到双击打不开的无后缀文件 */
function downloadNameOf(item: ArtifactItem): string {
  const ext = extOf(item)
  const name = item.fileName || (item.relativePath.split('/').pop() ?? 'artifact')
  return ext && !name.toLowerCase().endsWith(`.${ext}`) ? `${name}.${ext}` : name
}

/** blob 触发下载：file 接口 Content-Disposition 恒为 inline，直连 href 只会在页内预览；
 *  revoke 延迟 2s——Chrome 在 finalize 阶段才读 blob（与 JitPreviewViewer 已知坑同源） */
async function saveArtifact(path: string, filename: string): Promise<void> {
  const res = await fetch(path)
  if (!res.ok) throw new Error(`HTTP ${res.status}`)
  const url = URL.createObjectURL(await res.blob())
  const a = document.createElement('a')
  a.download = filename
  a.href = url
  a.style.display = 'none'
  document.body.appendChild(a)
  a.click()
  setTimeout(() => {
    a.remove()
    URL.revokeObjectURL(url)
  }, 2000)
}

/** 下载按钮：拉 blob 后按展示名落盘（含中文与扩展名，不依赖 Content-Disposition） */
function DownloadButton({
  path,
  filename,
  size = 'xs',
}: {
  path: string
  filename: string
  size?: 'xs' | 'sm'
}) {
  const [busy, setBusy] = useState(false)
  const [failed, setFailed] = useState(false)
  const handleClick = () => {
    setBusy(true)
    setFailed(false)
    saveArtifact(path, filename)
      .catch(() => setFailed(true))
      .finally(() => setBusy(false))
  }
  return (
    <span className="flex shrink-0 items-center gap-2">
      {failed && <span className="text-destructive text-xs">下载失败</span>}
      <Button loading={busy} onClick={handleClick} size={size} variant="outline">
        <DownloadIcon />
        下载
      </Button>
    </span>
  )
}

/** 渲染分发（移植自 f-artifact-preview/index.tsx，裁掉本项目用不到的类型） */
function ArtifactViewer({ path, ext, filename }: { path: string; ext: string; filename: string }) {
  const [text, setText] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)

  const isText = ext === 'md' || ext === 'txt'

  useEffect(() => {
    if (!isText) {
      setText(null)
      setError(null)
      return
    }
    let cancelled = false
    setText(null)
    setError(null)
    fetch(path)
      .then(async (res) => {
        if (!res.ok) throw new Error(`HTTP ${res.status}`)
        return res.text()
      })
      .then((t) => {
        if (!cancelled) setText(t)
      })
      .catch((e) => {
        if (!cancelled) setError(e instanceof Error ? e.message : String(e))
      })
    return () => {
      cancelled = true
    }
  }, [isText, path])

  if (isText) {
    if (error) {
      return <PreviewFallback filename={filename} path={path} text="预览加载失败，可下载查看" />
    }
    if (text != null) {
      return (
        <div className="mx-auto w-[80%] px-6 py-4">
          <Markdown>{text}</Markdown>
        </div>
      )
    }
    return <Spinner />
  }

  // 二进制类型：blob 拉取后交给对应渲染器
  return <BinaryViewer ext={ext} filename={filename} path={path} />
}

/** 二进制类型内部组件：blob 拉取 + 渲染分发（pptx → pptx-wasm；其余 → jit-viewer） */
function BinaryViewer({ path, ext, filename }: { path: string; ext: string; filename: string }) {
  const [blob, setBlob] = useState<Blob | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    setBlob(null)
    setError(null)
    fetch(path)
      .then(async (res) => {
        if (!res.ok) throw new Error(`HTTP ${res.status}`)
        return res.blob()
      })
      .then((b) => {
        if (!cancelled) setBlob(b)
      })
      .catch((e) => {
        if (!cancelled) setError(e instanceof Error ? e.message : String(e))
      })
    return () => {
      cancelled = true
    }
  }, [path])

  if (error) {
    return <PreviewFallback filename={filename} path={path} text="预览加载失败，可下载查看" />
  }
  if (!blob) return <Spinner />

  if (ext === 'pptx') {
    return (
      <Suspense fallback={<Spinner />}>
        <PptxPreviewViewer blob={blob} filename={filename} />
      </Suspense>
    )
  }
  return (
    <Suspense fallback={<Spinner />}>
      <JitPreviewViewer blob={blob} filename={filename} />
    </Suspense>
  )
}

/** 暂不支持预览的兜底：下载链 = 同一 file 接口 */
function PreviewFallback({
  path,
  filename,
  text,
}: {
  path: string
  filename: string
  text: string
}) {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 text-center">
      <FileTextIcon className="size-8 text-muted-foreground" />
      <p className="text-muted-foreground text-sm">{text}</p>
      <DownloadButton filename={filename} path={path} size="sm" />
    </div>
  )
}

/** 扩展名提取（relativePath 为机器真源，fileName 兜底） */
function extOf(item: ArtifactItem): string {
  const name = item.relativePath || item.fileName
  const ext = name.split('.').pop() ?? ''
  return ext.toLowerCase()
}

/** SideSheet 产物预览：80% 页宽抽屉；渲染分发按扩展名 */
export function ArtifactPreviewSheet({
  item,
  open,
  onOpenChange,
  projectId,
}: {
  item: ArtifactItem | null
  open: boolean
  onOpenChange: (v: boolean) => void
  projectId: number
}) {
  const ext = useMemo(() => (item ? extOf(item) : ''), [item])
  const path = item ? api.artifactFileUrl(projectId, item.id) : ''
  const filename = item ? downloadNameOf(item) : ''
  const supported = ['md', 'txt', 'docx', 'pdf', 'xlsx', 'xlsm', 'csv', 'pptx'].includes(ext)

  return (
    <Sheet onOpenChange={onOpenChange} open={open}>
      <SheetContent
        className="flex w-[80vw] flex-col p-0 sm:max-w-[80vw]"
        showCloseButton
        side="right"
      >
        {/* 下载入口常驻头部：所有类型都能下载，不依赖渲染分发是否走到兜底 */}
        <SheetHeader className="border-b pb-3">
          <div className="flex items-center gap-3 pe-10">
            <SheetTitle className="flex min-w-0 flex-1 items-center gap-2 text-base font-semibold">
              <FileTextIcon className="size-4 shrink-0 text-muted-foreground" />
              <span className="truncate">{item?.fileName ?? ''}</span>
              {item && (
                <>
                  <Badge size="sm" variant="info">
                    baseline{item.baselineVersionNo}
                  </Badge>
                  <Badge size="sm" variant="secondary">
                    {item.typeLabel}
                  </Badge>
                </>
              )}
            </SheetTitle>
            {item && <DownloadButton filename={filename} path={path} />}
          </div>
        </SheetHeader>
        <div className="min-h-0 flex-1 overflow-auto">
          {item && supported ? (
            <ArtifactViewer ext={ext} filename={filename} path={path} />
          ) : (
            item && (
              <PreviewFallback
                filename={filename}
                path={path}
                text="暂不支持预览，可下载查看"
              />
            )
          )}
        </div>
      </SheetContent>
    </Sheet>
  )
}
