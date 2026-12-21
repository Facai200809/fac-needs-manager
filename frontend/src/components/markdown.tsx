//! Markdown 渲染：agent 正文（GFM：表格 / 删除线 / 任务列表）。
//! 样式锚定 index.css 的 .md-body（气泡内 text-sm 基准排版）。

import ReactMarkdown from 'react-markdown'
import remarkGfm from 'remark-gfm'

export function Markdown({ children }: { children: string }) {
  return (
    <div className="md-body">
      <ReactMarkdown remarkPlugins={[remarkGfm]}>{children}</ReactMarkdown>
    </div>
  )
}
