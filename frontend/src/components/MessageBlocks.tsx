//! MessageBlocks：一条消息的 ContentBlock[] 渲染（对话气泡内部结构）
//!
//! 渲染规则（计划 04，UI 返工更新；工具聚合为「已调用 + 标签」行）：
//! - text → 正文段落（保留换行），一个块一段
//! - 连续的 reasoning / tool_use / tool_result 归组为一个 working-process 时间线
//!   （devl working-out-loud 适配版）：思考与工具步骤统一呈现，
//!   有 result 即 done，末尾无 result 的 tool_use 为 pending（黄警告）
//! - 连续 tool_use 聚合为「已调用 + 别名 ×N」标签行（tool-call-tags），点击标签展开详情
//! - tool_result 归属其 toolUseId 对应的聚合标签内展示：is_error 红徽标；
//!   suspended=true 不渲染（挂起卡片已结构化呈现同一信息）

import { Markdown } from '@/components/markdown'
import { WorkingProcess, type ProcessStep } from '@/components/working-process'
import { ToolCallGroup, type ToolCallItem } from '@/components/tool-call-tags'
import type { ContentBlock } from '@/types'

/** Agent 一个 turn 的正文（同一 turn 的 text 块合并成段） */
export interface AgentTurnTexts {
  /** 后端 turn 序号；本地落定消息为 null */
  turn: number | null
  texts: string[]
}

/** 渲染分段：正文段 与 过程时间线（保持原始时序） */
type Seg =
  | { kind: 'text'; text: string }
  | { kind: 'process'; steps: ProcessStep[] }

/** reasoning 取首个非空行作为步骤标签（截 80 字符），全文进 detail */
function reasoningLabel(reasoning: string): string {
  const line = reasoning
    .split('\n')
    .map((l) => l.trim())
    .find((l) => l.length > 0)
  if (!line) return '思考'
  return line.length > 80 ? `${line.slice(0, 80)}…` : line
}

const preCls =
  'overflow-x-auto rounded-md bg-code p-2.5 font-mono text-xs'

/**
 * Agent 正文气泡：灰色底、圆角与用户气泡镜像（左下角收口），
 * 气泡内按 turn 分节，节间以虚线轮次分隔（"---- 第 N 轮 ----"），正文走 Markdown 渲染。
 */
export function AgentTurns({ turns }: { turns: AgentTurnTexts[] }) {
  if (turns.length === 0) return null
  return (
    <div className="w-full rounded-lg rounded-bl-xs bg-muted px-3.5 py-2.5">
      {turns.map((t, i) => (
        <div key={i}>
          <TurnDivider label={t.turn != null ? `第 ${t.turn} 轮` : '本轮'} />
          {t.texts.map((text, j) => (
            <Markdown key={j}>{text}</Markdown>
          ))}
        </div>
      ))}
    </div>
  )
}

/** 轮次分隔线：两侧虚线 + 居中灰色小字 */
function TurnDivider({ label }: { label: string }) {
  return (
    <div
      aria-hidden
      className="my-4 flex items-center gap-2 text-muted-foreground text-xs select-none"
    >
      <span className="h-0 flex-1 border-t border-dashed border-border" />
      <span>{label}</span>
      <span className="h-0 flex-1 border-t border-dashed border-border" />
    </div>
  )
}

/**
 * ContentBlock[] → 气泡内部结构。
 * tool_result 不独立成块：归属到对应 tool_use 步骤内（时序上相邻出现，配对可读）。
 * 连续的 tool_use（其间仅穿插已配对的 tool_result）聚合为一个「已调用 + 标签」步骤，
 * 避免同批工具调用逐条刷屏；点击标签可展开逐次调用详情。
 */
export default function MessageBlocks({ blocks }: { blocks: ContentBlock[] }) {
  // toolUseId → tool_result 索引，供 tool_use 步骤配对
  const results = new Map<string, Extract<ContentBlock, { type: 'tool_result' }>>()
  for (const b of blocks) {
    if (b.type === 'tool_result') results.set(b.tool_use_id, b)
  }
  const consumedResults = new Set<string>()

  const segs: Seg[] = []
  const pushText = (text: string) => segs.push({ kind: 'text', text })
  const pushStep = (step: ProcessStep) => {
    const last = segs.at(-1)
    if (last?.kind === 'process') last.steps.push(step)
    else segs.push({ kind: 'process', steps: [step] })
  }

  let i = 0
  while (i < blocks.length) {
    const block = blocks[i]

    if (block.type === 'text') {
      pushText(block.text)
      i += 1
      continue
    }

    if (block.type === 'reasoning') {
      pushStep({
        key: `reasoning-${i}`,
        label: reasoningLabel(block.reasoning),
        state: 'done',
        detail: (
          <pre className={`${preCls} whitespace-pre-wrap`}>{block.reasoning}</pre>
        ),
      })
      i += 1
      continue
    }

    if (block.type === 'tool_use') {
      // 收集连续 tool_use（其间允许穿插已配对的 tool_result，一并消费）
      const calls: ToolCallItem[] = []
      let j = i
      while (j < blocks.length) {
        const b = blocks[j]
        if (b.type === 'tool_use') {
          const result = results.get(b.id)
          if (result) consumedResults.add(result.tool_use_id)
          calls.push({
            key: b.id || `tool-${j}`,
            name: b.name,
            input: b.input,
            result: result
              ? { content: result.content, isError: result.is_error }
              : null,
          })
          j += 1
          continue
        }
        if (
          b.type === 'tool_result' &&
          (consumedResults.has(b.tool_use_id) || b.suspended)
        ) {
          j += 1
          continue
        }
        break
      }

      // 状态聚合：有未返回的调用 → pending；否则有失败 → error；全成 → done。
      // 无配对 result 的 tool_use：挂起（挂起卡片呈现）或历史遗留，
      // 一律 pending 黄警告——不冒充"进行中"的旋转环
      const anyPending = calls.some((c) => c.result == null)
      const anyError = calls.some((c) => c.result?.isError)
      pushStep({
        key: `tools-${i}`,
        label: '工具调用',
        state: anyPending ? 'pending' : anyError ? 'error' : 'done',
        content: <ToolCallGroup calls={calls} />,
      })
      i = j
      continue
    }

    // tool_result：suspended 不渲染（挂起卡片呈现同样信息）；
    // 已归属的不重复渲染；孤立 result 兜底为独立步骤
    if (block.type !== 'tool_result') {
      i += 1
      continue
    }
    if (block.suspended) {
      i += 1
      continue
    }
    if (consumedResults.has(block.tool_use_id)) {
      i += 1
      continue
    }
    pushStep({
      key: `result-${i}`,
      label: block.is_error ? '工具结果（失败）' : '工具结果',
      state: block.is_error ? 'error' : 'done',
      detail: <pre className={preCls}>{block.content}</pre>,
    })
    i += 1
  }

  return (
    <div className="space-y-2">
      {segs.map((seg, i) =>
        seg.kind === 'text' ? (
          <p className="whitespace-pre-wrap" key={i}>
            {seg.text}
          </p>
        ) : (
          <WorkingProcess
            key={i}
            running={seg.steps.some((s) => s.state === 'active')}
            steps={seg.steps}
          />
        ),
      )}
    </div>
  )
}
