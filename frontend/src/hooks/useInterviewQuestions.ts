//! useInterviewQuestions：访谈题卡 GET 单真源（ADR-018 决策 5 单通道修订）
//!
//! 数据唯一路径是 GET /interview/questions（倒序分页，游标 = cardId）；
//! 题卡 SSE 降级为无 payload 信号（question_cards_changed），收到信号或
//! 重连成功（onopen）即重拉首页——SSE 不进列表，不存在双数据源合并与
//! 游标错位问题（旧 sseArrivedRef 防御随合并逻辑一并删除）。

import { useCallback, useEffect, useRef, useState } from 'react'
import { api, questionsStreamUrl } from '@/api'
import type { QuestionCardDto } from '@/types'

/** 每页条数（一场访谈几十张卡，两三页即覆盖全量） */
const PAGE_SIZE = 20

export function useInterviewQuestions(projectId: number | null): {
  cards: QuestionCardDto[]
  /** 是否还有更早的历史（loadMore 后不足一页 = 无） */
  hasMore: boolean
  loadMore(): void
} {
  const [cards, setCards] = useState<QuestionCardDto[]>([])
  const [hasMore, setHasMore] = useState(false)
  /** 最新一页卡片中的最小 cardId（loadMore 游标），ref 避免闭包过期 */
  const cursorRef = useRef<number | undefined>(undefined)

  const load = useCallback(
    (projectId: number) => {
      api
        .listQuestionCards(projectId, undefined, PAGE_SIZE)
        .then((page) => {
          setCards(page)
          setHasMore(page.length >= PAGE_SIZE)
          cursorRef.current = page.at(-1)?.cardId
        })
        .catch(() => {})
    },
    [],
  )

  useEffect(() => {
    if (projectId == null) {
      setCards([])
      setHasMore(false)
      cursorRef.current = undefined
      return
    }
    setCards([])
    setHasMore(false)
    cursorRef.current = undefined
    load(projectId)

    const es = new EventSource(questionsStreamUrl(projectId))
    // 信号只触发重拉（数据只在 GET）；onopen 兜底覆盖"信号丢失的断连窗口"
    const reload = (): void => load(projectId)
    es.onopen = reload
    es.addEventListener('question_cards_changed', reload as EventListener)
    // 断线由 EventSource 原生自动重连，重连成功 onopen 触发重拉
    return () => {
      es.removeEventListener('question_cards_changed', reload as EventListener)
      es.close()
    }
  }, [projectId, load])

  const loadMore = useCallback(() => {
    if (projectId == null || cursorRef.current == null) return
    api
      .listQuestionCards(projectId, cursorRef.current, PAGE_SIZE)
      .then((page) => {
        setCards((prev) => {
          const known = new Set(prev.map((c) => c.cardId))
          const older = page.filter((c) => !known.has(c.cardId))
          return [...prev, ...older]
        })
        setHasMore(page.length >= PAGE_SIZE)
        if (page.length > 0) {
          cursorRef.current = page.at(-1)?.cardId
        }
      })
      .catch(() => {})
  }, [projectId])

  return { cards, hasMore, loadMore }
}
