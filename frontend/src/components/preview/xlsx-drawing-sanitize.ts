// ExcelJS 4.4.0（jit-viewer 内置）只认根标签为 `xdr:wsDr` 的 drawing 部件：
// 默认命名空间 `<wsDr xmlns="...">` 会被解析成 undefined，随后 reconcile 读取
// `drawing.anchors` 抛 "Cannot read properties of undefined (reading 'anchors')"
// （exceljs#2591，修复 PR #3051 尚未发版）。预览前把这类部件替换成空的合法
// drawing，保留 rels 与 worksheet 引用，避免产生悬挂关系。
// （移植自 fac-ai-panel f-artifact-preview/xlsx-drawing-sanitize.ts，仅去注释风格对齐）
import { unzipSync, zipSync } from 'fflate'

const XLSX_MIME =
  'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet'
const DRAWING_PART_RE = /^xl\/drawings\/[^/]+\.xml$/i
const EMPTY_DRAWING = new TextEncoder().encode(
  '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    '<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"/>',
)

/** drawing XML 根标签是否为带前缀的 `xdr:wsDr`（与 ExcelJS 的 tag 判定一致） */
function isExcelJsDrawing(xml: Uint8Array): boolean {
  // UTF-16 drawing 极罕见且 Office 不会产出，放行避免误替换
  if (xml[0] === 0xff && xml[1] === 0xfe) return true
  const head = new TextDecoder()
    .decode(xml.subarray(0, 4096))
    .replace(/<!--[\s\S]*?-->/g, '')
    .replace(/<\?[\s\S]*?\?>/g, '')
  return head.match(/<([^\s/>]+)/)?.[1] === 'xdr:wsDr'
}

/** 清洗 xlsx 中 ExcelJS 无法解析的 drawing 部件；解包失败或无需改动时原样返回 */
export default async function sanitizeXlsxDrawings(blob: Blob): Promise<Blob> {
  try {
    const entries = unzipSync(new Uint8Array(await blob.arrayBuffer()))
    let changed = false
    for (const name of Object.keys(entries)) {
      if (!DRAWING_PART_RE.test(name) || isExcelJsDrawing(entries[name])) continue
      entries[name] = EMPTY_DRAWING
      changed = true
    }
    if (!changed) return blob
    return new Blob([zipSync(entries)], { type: blob.type || XLSX_MIME })
  } catch {
    return blob
  }
}
