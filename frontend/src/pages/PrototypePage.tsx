//! PrototypePage：产品原型页（ADR-021）
//!
//! 基线版本切换（仅 sealed，原型与基线一对一）+ iframe 目录级预览 + 生成按钮 +
//! 生成状态。数据流：baselines/artifacts 走既有 REST；生成状态走 usePrototypeStream
//! （batch=0 run 生命周期 + prototype artifact_updated 刷新预览）。聊天流零侵入。

import { useCallback, useEffect, useState } from 'react'
import { api } from '@/api'
import FullPage from '@/components/FullPage'
import { PrototypeProcessSheet } from '@/components/prototype-process-sheet'
import { Button } from '@/components/ui/button'
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { usePrototypeStream } from '@/hooks/usePrototypeStream'
import type { ArtifactItem, BaselineOut } from '@/types'

export default function PrototypePage(props: { selectedProjectId: number | null }) {
  const pid = props.selectedProjectId
  const stream = usePrototypeStream(pid)

  const [baselines, setBaselines] = useState<BaselineOut[]>([])
  const [selectedBaseline, setSelectedBaseline] = useState<number | null>(null)
  const [artifacts, setArtifacts] = useState<ArtifactItem[]>([])
  const [generating, setGenerating] = useState(false)
  const [error, setError] = useState<string | null>(null)
  /** 生成过程抽屉开关（running 时点按钮打开） */
  const [processOpen, setProcessOpen] = useState(false)

  /** 基线列表（仅 sealed，versionNo 降序）；默认选中最新 sealed */
  const loadBaselines = useCallback(() => {
    if (pid == null) return
    api
      .listBaselines(pid)
      .then((bs) => {
        const sealed = bs.filter((b) => b.status === 'sealed')
        setBaselines(sealed)
        setSelectedBaseline((prev) =>
          prev != null && sealed.some((b) => b.id === prev)
            ? prev
            : (sealed[0]?.id ?? null),
        )
      })
      .catch((e) => setError(String(e.message ?? e)))
  }, [pid])

  /** 产物列表（原型行按 baselineId 过滤定位；artifact_updated 事件驱动重拉） */
  const loadArtifacts = useCallback(() => {
    if (pid == null) return
    api.listArtifacts(pid).then(setArtifacts).catch(() => {})
  }, [pid])

  useEffect(() => {
    loadBaselines()
    loadArtifacts()
    setError(null)
  }, [pid, loadBaselines, loadArtifacts])

  // 覆盖登记/新登记的 artifact_updated → 重拉 artifacts（预览随 updatedAt 刷新）
  useEffect(() => {
    if (stream.lastArtifactEvent != null) loadArtifacts()
  }, [stream.lastArtifactEvent, loadArtifacts])

  // run 生命周期同步本地按钮态（生成中置灰）
  useEffect(() => {
    setGenerating(stream.phase === 'running')
    if (stream.phase === 'failed') setError(stream.error ?? '原型生成失败')
    if (stream.phase === 'completed') setError(null)
  }, [stream.phase, stream.error])

  /** 当前基线的原型登记行（一对一覆盖语义，至多一行） */
  const proto = artifacts.find(
    (a) => a.artifactType === 'prototype' && a.baselineId === selectedBaseline,
  )

  async function generate() {
    if (pid == null || selectedBaseline == null) return
    setGenerating(true)
    setError(null)
    try {
      await api.generatePrototype(pid, { baselineId: selectedBaseline })
    } catch (e) {
      setGenerating(false)
      setError(e instanceof Error ? e.message : String(e))
    }
  }

  const baselineItems = baselines.map((b) => ({
    value: String(b.id),
    label: `基线 v${b.versionNo}`,
  }))
  const running = generating || stream.phase === 'running'

  return (
    <FullPage>
      <div className="flex h-full flex-col px-6 py-8">
        {/* ── 顶栏：基线切换 + 生成按钮 ── */}
        <div className="mb-4 flex items-center justify-between">
          <h1 className="text-lg font-semibold">产品原型</h1>
          <div className="flex items-center gap-2">
            {baselines.length > 0 && (
              <Select
                items={baselineItems}
                value={selectedBaseline != null ? String(selectedBaseline) : undefined}
                onValueChange={(v) => {
                  if (v != null) setSelectedBaseline(Number(v))
                }}
              >
                <SelectTrigger aria-label="选择基线版本" className="w-36 cursor-pointer" size="sm">
                  <SelectValue />
                </SelectTrigger>
                <SelectPopup>
                  {baselineItems.map((it) => (
                    <SelectItem key={it.value} value={it.value}>
                      {it.label}
                    </SelectItem>
                  ))}
                </SelectPopup>
              </Select>
            )}
            <Button
              size="sm"
              disabled={pid == null || selectedBaseline == null}
              onClick={() => {
                // 生成中按钮变"看过程"入口（可点击）；闲时才是生成触发
                if (running) {
                  setProcessOpen(true)
                  return
                }
                void generate()
              }}
              title={
                baselines.length === 0
                  ? '需先定稿（sealed）一个基线才能生成产品原型'
                  : running
                    ? '查看本轮生成的运行过程'
                    : `基于基线 v${baselines.find((b) => b.id === selectedBaseline)?.versionNo ?? ''} 全量生成（覆盖旧原型）`
              }
            >
              {running ? '生成中，点击看过程' : '生成产品原型'}
            </Button>
          </div>
        </div>

        {/* ── 状态条：失败/预算耗尽提示（生成失败保留原 iframe 内容）── */}
        {error && (
          <p className="mb-4 rounded-md border border-destructive/25 bg-destructive/8 p-2 text-sm text-destructive">
            {error}
          </p>
        )}

        {/* ── 主体：iframe 预览 / 空态 ── */}
        {proto != null ? (
          <iframe
            key={`${proto.id}-${proto.updatedAt}`}
            title="产品原型预览"
            src={`${api.prototypePreviewUrl(pid!, proto.id)}?v=${proto.updatedAt}`}
            className="min-h-0 w-full flex-1 rounded-md border bg-white"
          />
        ) : (
          <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2 text-sm text-muted-foreground">
            <p>
              {baselines.length === 0
                ? '项目尚无已定稿（sealed）基线——定稿后即可生成产品原型'
                : '该基线尚未生成产品原型'}
            </p>
          </div>
        )}
      </div>

      {/* 生成过程抽屉：batch=0 过程流（思考/工具/正文）按聊天流方案渲染 */}
      <PrototypeProcessSheet
        onOpenChange={setProcessOpen}
        open={processOpen}
        phase={stream.phase}
        streamingText={stream.streamingText}
        streamingThinking={stream.streamingThinking}
        turns={stream.streamingTurns}
      />
    </FullPage>
  )
}
