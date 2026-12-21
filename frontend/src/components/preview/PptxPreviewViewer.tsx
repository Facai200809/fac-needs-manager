//! PPTX 预览封装（重型：pptx-wasm → Rust WASM 解析渲染）。独立模块 + default export，
//! 供外层 React.lazy 动态导入，避免 WASM 运行时进入主包首屏。
//! （移植自 fac-ai-panel f-artifact-preview/PptxPreviewViewer.tsx：剥离 semi-ui，
//! 分页/下载工具栏改 Tailwind + ui/Button；保留翻页与下载兜底逻辑）

import { useState } from 'react'
import { DownloadIcon } from 'lucide-react'
import { PresentationViewer } from 'pptx-wasm/react'
import { Button } from '@/components/ui/button'

interface PptxPreviewViewerProps {
  blob: Blob
  filename: string
}

/**
 * PPTX 预览：jit-viewer 内嵌的解析器对部分 PPTX 静默产出 0 张幻灯片（黑屏），
 * 故 PPTX 类型改走 pptx-wasm（MIT，Rust→WASM 纯前端解析渲染，保真度最佳）。
 */
export default function PptxPreviewViewer({ blob, filename }: PptxPreviewViewerProps) {
  const [slide, setSlide] = useState(0)
  const [slideCount, setSlideCount] = useState(0)
  const [renderError, setRenderError] = useState<string | null>(null)

  /** 下载当前 PPTX：以正确 MIME 重建 Blob（fetch 链路返回空 type），走原文件名触发浏览器下载 */
  const triggerDownload = () => {
    const type =
      'application/vnd.openxmlformats-officedocument.presentationml.presentation'
    const file = blob.type === type ? blob : new Blob([blob], { type })
    const url = URL.createObjectURL(file)
    const a = document.createElement('a')
    a.href = url
    a.download = filename || 'presentation.pptx'
    document.body.appendChild(a)
    a.click()
    a.remove()
    URL.revokeObjectURL(url)
  }

  if (renderError) {
    return (
      <div className="flex h-full items-center justify-center">
        <div className="text-center">
          <p className="text-sm font-medium">预览失败</p>
          <p className="mt-1 text-muted-foreground text-xs">{renderError}</p>
        </div>
      </div>
    )
  }

  return (
    <div className="flex h-full flex-col">
      <div className="min-h-0 flex-1">
        <PresentationViewer
          fit="contain"
          height="100%"
          keyboard
          onError={(err) => setRenderError(err.message)}
          onLoad={(info) => setSlideCount(info.slideCount)}
          onSlideChange={setSlide}
          slide={slide}
          src={blob}
          width="100%"
        />
      </div>
      {/* 底部工具栏：多页时翻页控件 + 常驻「下载」兜底 */}
      <div className="flex items-center justify-end gap-4 border-t px-4 py-2">
        {slideCount > 1 && (
          <div className="flex items-center gap-4">
            <Button
              disabled={slide <= 0}
              onClick={() => setSlide((s) => Math.max(0, s - 1))}
              size="sm"
              variant="outline"
            >
              上一页
            </Button>
            <span className="text-muted-foreground text-xs tabular-nums">
              {slide + 1} / {slideCount}
            </span>
            <Button
              disabled={slide >= slideCount - 1}
              onClick={() => setSlide((s) => Math.min(slideCount - 1, s + 1))}
              size="sm"
              variant="outline"
            >
              下一页
            </Button>
          </div>
        )}
        <Button onClick={triggerDownload} size="sm" variant="outline">
          <DownloadIcon className="size-3.5" />
          下载
        </Button>
      </div>
    </div>
  )
}
