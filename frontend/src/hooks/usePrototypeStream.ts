//! usePrototypeStream：主 stream 中 batch=0 系统管线事件的原型页消费切片
//!
//! 只关注：run 生命周期（batch===0 过滤）+ artifact_updated（artifactType==='prototype'）。
//! 数据流与 useProjectStream 同源（/api/projects/{id}/stream），过滤口径互补——
//! 对话页忽略 batch=0，本 hook 只收 batch=0；artifact 事件双页共用（原型页按
//! artifactType 过滤刷新预览）。

import { useEffect, useReducer } from 'react'
import { streamUrl } from '@/api'
import type {
  ArtifactUpdatedEvent,
  RunFailedEvent,
  RunFinishedEvent,
  RunStatusEvent,
} from '@/types'

/** 原型生成生命周期（生成中/失败/完成三态 + 闲时 idle） */
export type PrototypePhase = 'idle' | 'running' | 'failed' | 'completed' | 'budget_exhausted'

interface PrototypeStreamState {
  phase: PrototypePhase
  /** 失败时的错误文本（run_failed / run_status failed 还原） */
  error: string | null
  /** 最近一次 prototype artifact_updated 事件（覆盖登记后刷新预览） */
  lastArtifactEvent: ArtifactUpdatedEvent | null
  connected: boolean
}

type Action =
  | { type: 'connected'; value: boolean }
  | { type: 'run_status'; payload: RunStatusEvent }
  | { type: 'run_started' }
  | { type: 'run_finished'; payload: RunFinishedEvent }
  | { type: 'run_failed'; payload: RunFailedEvent }
  | { type: 'artifact'; payload: ArtifactUpdatedEvent }
  | { type: 'reset' }

const initialState: PrototypeStreamState = {
  phase: 'idle',
  error: null,
  lastArtifactEvent: null,
  connected: false,
}

function reducer(state: PrototypeStreamState, action: Action): PrototypeStreamState {
  switch (action.type) {
    case 'connected':
      return { ...state, connected: action.value }
    case 'reset':
      return initialState
    case 'run_started':
      return { ...state, phase: 'running', error: null }
    case 'run_status': {
      const p = action.payload
      if (p.status === 'running') return { ...state, phase: 'running' }
      if (p.status === 'failed') {
        return { ...state, phase: 'failed', error: p.error ?? '原型生成失败' }
      }
      if (p.status === 'completed' || p.status === 'budget_exhausted') {
        return {
          ...state,
          phase: p.status,
          error: p.status === 'budget_exhausted' ? '本轮生成预算耗尽，成果已保存，可重新生成' : null,
        }
      }
      return state
    }
    case 'run_finished':
      return {
        ...state,
        phase: action.payload.status,
        error:
          action.payload.status === 'budget_exhausted'
            ? '本轮生成预算耗尽，成果已保存，可重新生成'
            : null,
      }
    case 'run_failed':
      return { ...state, phase: 'failed', error: action.payload.error }
    case 'artifact':
      return { ...state, lastArtifactEvent: action.payload }
  }
}

const EVENT_NAMES = ['run_status', 'run_started', 'run_finished', 'run_failed', 'artifact_updated'] as const

export function usePrototypeStream(projectId: number | null): PrototypeStreamState {
  const [state, dispatch] = useReducer(reducer, initialState)

  useEffect(() => {
    if (projectId == null) {
      dispatch({ type: 'reset' })
      return
    }
    dispatch({ type: 'reset' })
    const es = new EventSource(streamUrl(projectId))

    es.onopen = () => dispatch({ type: 'connected', value: true })
    es.onerror = () => dispatch({ type: 'connected', value: false })

    const parse = (e: MessageEvent): unknown => {
      try {
        return JSON.parse(e.data)
      } catch {
        return null
      }
    }
    const handlers: Record<(typeof EVENT_NAMES)[number], (e: MessageEvent) => void> = {
      run_status: (e) => {
        const p = parse(e) as RunStatusEvent | null
        // 只收 batch=0 系统管线 run（聊天 run 事件由对话页消费）
        if (p && p.batch === 0) dispatch({ type: 'run_status', payload: p })
      },
      run_started: (e) => {
        const p = parse(e) as { batch?: number } | null
        if (p && p.batch === 0) dispatch({ type: 'run_started' })
      },
      run_finished: (e) => {
        const p = parse(e) as RunFinishedEvent | null
        if (p && p.batch === 0) dispatch({ type: 'run_finished', payload: p })
      },
      run_failed: (e) => {
        const p = parse(e) as RunFailedEvent | null
        if (p && p.batch === 0) dispatch({ type: 'run_failed', payload: p })
      },
      artifact_updated: (e) => {
        const p = parse(e) as ArtifactUpdatedEvent | null
        if (p && p.artifactType === 'prototype') dispatch({ type: 'artifact', payload: p })
      },
    }
    for (const name of EVENT_NAMES) {
      es.addEventListener(name, handlers[name])
    }
    return () => {
      for (const name of EVENT_NAMES) {
        es.removeEventListener(name, handlers[name])
      }
      es.close()
    }
  }, [projectId])

  return state
}
