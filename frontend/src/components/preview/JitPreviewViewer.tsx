//! jit-viewer 封装（重型：依赖 three/pdfjs-dist/dxf-viewer）。独立模块 + default export，
//! 供外层 React.lazy 动态导入，避免这些重库进入主包首屏。
//! （移植自 fac-ai-panel f-artifact-preview/JitPreviewViewer.tsx：剥离 semi-ui，
//! 工具栏/错误兜底改 Tailwind + ui/Button，保留渲染内核与已知坑规避）

import { useCallback, useEffect, useRef, useState } from 'react'
import { DownloadIcon } from 'lucide-react'
import {
  createViewer,
  detectFileType,
  type FileType,
  type ToolbarConfig,
  type ViewerInstance,
} from 'jit-viewer'
import 'jit-viewer/style.css'
import sanitizeXlsxDrawings from './xlsx-drawing-sanitize'

interface JitPreviewViewerProps {
  blob: Blob
  filename: string
}

/**
 * 构造 jit-viewer 工具栏配置：仅隐藏其内置「下载」按钮。
 * 原因：jit-viewer 的 downloadFile 在 link.click() 后【同步】revokeObjectURL，
 * Chrome 在 finalize 阶段读不到 blob，下载永远卡在「未确认 .crdownload」。
 */
function buildToolbarConfig(type: FileType): ToolbarConfig {
  const defaults: Record<string, string[]> = {
    video: ['zoom', 'fullscreen', 'video'],
    model3d: ['fullscreen', 'model3d'],
  }
  const types = defaults[type] ?? ['zoom', 'rotate', 'fullscreen', 'pagination']
  return { items: types.map((t) => ({ type: t })), position: 'top' }
}

const EXCEL_FILENAME_RE = /\.(xlsx|xlsm)$/i

// 解析期的原始异常对用户无意义，按已知根因给出可行动提示
const FRIENDLY_ERRORS: ReadonlyArray<readonly [RegExp, string]> = [
  [/reading 'anchors'/, '该表格包含预览引擎暂不支持的图形对象，请下载后查看'],
]

function toFriendlyErrorMessage(message: string | undefined): string {
  const raw = message || '产物渲染失败'
  return FRIENDLY_ERRORS.find(([pattern]) => pattern.test(raw))?.[1] ?? raw
}

/** 非 PPTX 产物预览主体：blob 就绪后挂载 Viewer 实例；渲染期错误兜底展示（不白屏） */
export default function JitPreviewViewer({ blob, filename }: JitPreviewViewerProps) {
  const containerRef = useRef<HTMLDivElement | null>(null)
  const viewerRef = useRef<ViewerInstance | null>(null)
  const [renderError, setRenderError] = useState<string | null>(null)

  // 安全下载：替代 jit-viewer 内置 download（其 click 后同步 revokeObjectURL 会卡 .crdownload）
  const handleDownload = useCallback(() => {
    const url = URL.createObjectURL(blob)
    const link = document.createElement('a')
    link.href = url
    link.download = filename || 'download'
    link.style.display = 'none'
    document.body.appendChild(link)
    link.click()
    // 延迟撤销：Chrome 在下载 finalize/重命名阶段才读取 blob
    setTimeout(() => {
      link.remove()
      URL.revokeObjectURL(url)
    }, 2000)
  }, [blob, filename])

  useEffect(() => {
    const el = containerRef.current
    if (!el) return
    let cancelled = false
    let viewer: ViewerInstance | null = null
    setRenderError(null)

    const mount = (source: Blob) => {
      if (cancelled) return
      // jit-viewer 对纯 Blob 仅按 MIME 识别类型（空 MIME → unknown），
      // 转为带文件名的 File 才能按扩展名识别（File 是 Blob 子类）
      const file = new File([source], filename, { type: source.type || '' })
      // 显式指定类型，避免自动识别不稳落到 unknown → 全黑
      const type = detectFileType(file, filename)
      // 用容器实测像素尺寸：pptx/docx 渲染器以「容器宽度」计算 scale，字符串或 0 宽 → 0px 全黑
      const rect = el.getBoundingClientRect()
      viewer = createViewer({
        target: el,
        file,
        type,
        filename,
        theme: 'light',
        toolbar: buildToolbarConfig(type),
        width: rect.width > 0 ? rect.width : '100%',
        height: rect.height > 0 ? rect.height : 640,
        onError: (err: Error) => {
          if (!cancelled) setRenderError(toFriendlyErrorMessage(err?.message))
        },
      })
      viewerRef.current = viewer
      void viewer.mount()
    }

    // ExcelJS 对非 xdr:wsDr 根的 drawing 解析崩溃，预览前先清洗
    if (EXCEL_FILENAME_RE.test(filename)) {
      void sanitizeXlsxDrawings(blob).then(mount)
    } else {
      mount(blob)
    }

    return () => {
      cancelled = true
      viewer?.destroy()
      viewerRef.current = null
    }
  }, [blob, filename])

  return (
    <div className="relative h-full w-full">
      <div className="h-full w-full" ref={containerRef} />
      {renderError && (
        <div className="absolute inset-0 flex items-center justify-center bg-background/90">
          <div className="text-center">
            <p className="text-sm font-medium">预览失败</p>
            <p className="mt-1 max-w-80 text-muted-foreground text-xs leading-5">{renderError}</p>
          </div>
        </div>
      )}
      {/* 悬浮安全下载按钮：jit-viewer 内置下载有 revoke bug，自实现替代 */}
      <button
        aria-label="下载文件"
        className="absolute right-4 bottom-4 z-10 flex size-11 items-center justify-center rounded-full bg-primary text-primary-foreground shadow-lg transition-transform hover:scale-105"
        onClick={handleDownload}
        type="button"
      >
        <DownloadIcon className="size-5" />
      </button>
    </div>
  )
}
