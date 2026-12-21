//! useRequirementEvents：订阅 SSE 需求域事件（看板/提示卡即时刷新）
//!
//! 独立于 useProjectStream：看板页不需要对话状态机，只要一个轻量事件回调。
//! 连接生命周期随 projectId（切项目重连），断线由 EventSource 自动重连。
//! seal 结果事件：baseline_sealed / seal_blocked 由模型调 baseline_seal 工具
//! 路径触发（ADR-019 决策 1 修订，定稿唯一收口 = 对话管线），RequirementsPage 消费。

import { useEffect, useRef } from 'react'
import { streamUrl } from '@/api'
import type { RequirementUpdatedEvent } from '@/types'

/** seal 结果事件 payload（镜像 api.rs / runner.rs，camelCase） */
export interface BaselineSealedEvent {
  baselineId: number
  versionNo: number
  sealedAt: number
}

export interface SealBlockedEvent {
  unconfirmedCount: number
}

export function useRequirementEvents(
  projectId: number | null,
  onEvent: (e: RequirementUpdatedEvent) => void,
  onSeal?: {
    onSealed(e: BaselineSealedEvent): void
    onSealBlocked(e: SealBlockedEvent): void
  },
) {
  // 回调经 ref 透传：调用方闭包变化不重连
  const cbRef = useRef(onEvent)
  cbRef.current = onEvent
  const sealRef = useRef(onSeal)
  sealRef.current = onSeal

  useEffect(() => {
    if (projectId == null) return
    const es = new EventSource(streamUrl(projectId))
    const requirementHandler = (e: MessageEvent) => {
      try {
        cbRef.current(JSON.parse(e.data) as RequirementUpdatedEvent)
      } catch {
        // 形状漂移事件静默丢弃（刷新兜底）
      }
    }
    es.addEventListener('requirement_updated', requirementHandler)
    // seal 结果事件：payload 各取所需，形状漂移静默丢弃（重载兜底）
    const sealedHandler = (e: MessageEvent) => {
      try {
        sealRef.current?.onSealed(JSON.parse(e.data) as BaselineSealedEvent)
      } catch {
        // 非 JSON 事件静默丢弃
      }
    }
    const blockedHandler = (e: MessageEvent) => {
      try {
        sealRef.current?.onSealBlocked(JSON.parse(e.data) as SealBlockedEvent)
      } catch {
        // 非 JSON 事件静默丢弃
      }
    }
    es.addEventListener('baseline_sealed', sealedHandler)
    es.addEventListener('seal_blocked', blockedHandler)
    return () => {
      es.removeEventListener('requirement_updated', requirementHandler)
      es.removeEventListener('baseline_sealed', sealedHandler)
      es.removeEventListener('seal_blocked', blockedHandler)
      es.close()
    }
  }, [projectId])
}
