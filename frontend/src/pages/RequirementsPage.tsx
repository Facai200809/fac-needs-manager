//! 需求看板 + 基线页（ADR-004 修订：三列看板 + 用户操作通道）
//!
//! 要点（计划 006-07）：
//! - 看板三列与运行事实一一对应：待确认（drafted）/ 已确认（confirmed）/ 已归档
//!   （baselined）；已废弃（retire 软删行）走独立筛选视图，卡片只读不可点
//! - 确认/回退/废弃走详情抽屉操作组（POST 动作端点，确认权在人）：
//!   baselined 行无操作组（终态禁写是结构性事实，渲染永远不可点的按钮是噪音）
//! - 置灰规则：无 open 基线（baselines/active 204）→ 全部动作置灰，
//!   tooltip"需先开新变更周期"（守卫真源在后端，前端提前渲染同一判定）
//! - "修改意见"宏：不自动发送——写 sessionStorage 跳转 ChatPage 预填输入框
//!   （跨页一次性消费，不经 URL/store）
//! - SSE requirement_updated 驱动看板与抽屉即时刷新
//! - 详情点击才请求（惰性拉取），看板打开快
//!
//! devl 参考组件对照结论：kanban-board 以拖拽写操作为核心（团队看板 block），
//! 与状态分列诉求冲突——不采用，用 coss 卡片自组。

import { useCallback, useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { CircleAlertIcon, CircleCheckIcon } from 'lucide-react'
import { api } from '@/api'
import FullPage from '@/components/FullPage'
import { RequirementHintCard } from '@/components/requirement-hint-card'
import {
  AlertDialog,
  AlertDialogClose,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogPopup,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Drawer,
  DrawerBackdrop,
  DrawerDescription,
  DrawerHeader,
  DrawerPanel,
  DrawerPortal,
  DrawerPopup,
  DrawerTitle,
  DrawerViewport,
} from '@/components/ui/drawer'
import {
  SegmentedControl,
  SegmentedControlItem,
} from '@/components/ui/segmented-control'
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Separator } from '@/components/ui/separator'
import { Textarea } from '@/components/ui/textarea'
import {
  Tooltip,
  TooltipPopup,
  TooltipTrigger,
} from '@/components/ui/tooltip'
import { useRequirementEvents } from '@/hooks/useRequirementEvents'
import type { SealBlockedEvent, BaselineSealedEvent } from '@/hooks/useRequirementEvents'
import {
  openRequirementKey,
  pendingPromptKey,
} from '@/lib/requirement-transfer'
import { cn } from '@/lib/utils'
import type {
  BaselineOut,
  RequirementDetail,
  RequirementOut,
} from '@/types'

export interface RequirementsPageProps {
  /** App 下发，与对话页共享 */
  selectedProjectId: number | null
}

/** 状态分列顺序 = 领域状态机流向（ADR-004 修订三态），色 = coss 标准语义色；
 *  分栏底色 = Semi 色卡 0 档（待确认淡黄 / 已确认淡绿 / 已归档淡灰） */
const STATUS_COLUMNS = [
  { key: 'drafted', label: '待确认', dot: 'bg-info', bg: 'var(--semi-yellow-0)' },
  { key: 'confirmed', label: '已确认', dot: 'bg-success', bg: 'var(--semi-green-0)' },
  { key: 'baselined', label: '已归档', dot: 'bg-muted-foreground', bg: undefined },
] as const

/** 跨页传递 key 统一收口在 lib/requirement-transfer（对话页提示卡共用） */

/** 定稿预填指令（ADR-019 决策 1 修订，定稿唯一收口 = 对话管线）：文案显式
 *  闭环"出确认卷 → 确认 → 调闭合工具 → 缺口先消化再闭合"，降低模型漏调
 *  工具的概率（守卫兜底安全方向） */
const SEAL_INSTRUCTION_PROMPT =
  '当前基线所有需求条目均已确认，请发起基线定稿：先出定稿确认卷让我确认，' +
  '确认后调用基线闭合工具执行定稿；若审计返回缺口清单，请先消化缺口（出题/改稿）再闭合。'

function formatTime(ms: number): string {
  return new Date(ms).toLocaleString('zh-CN', { hour12: false })
}

/** 验收标准条目展示串（JSON 数组形状；字符串原样，其余 JSON 序列化） */
function criteriaList(value: unknown): string[] {
  if (!Array.isArray(value)) return []
  return value.map((v) => (typeof v === 'string' ? v : JSON.stringify(v)))
}

/** 后端错误体两种形状：纯文本 / JSON {reason, message}；统一取人话 */
function errorText(e: unknown): string {
  const raw = e instanceof Error ? e.message : String(e)
  try {
    const parsed = JSON.parse(raw) as { message?: string }
    if (parsed.message) return parsed.message
  } catch {
    // 纯文本错误体
  }
  return raw
}

export default function RequirementsPage(props: RequirementsPageProps) {
  const navigate = useNavigate()
  const [requirements, setRequirements] = useState<RequirementOut[]>([])
  const [retired, setRetired] = useState<RequirementOut[]>([])
  const [view, setView] = useState<'board' | 'retired'>('board')
  const [hasOpenBaseline, setHasOpenBaseline] = useState(true)
  /** 活跃 open 基线（定稿条件提示卡判定用；null = 无 open 基线） */
  const [activeBaseline, setActiveBaseline] = useState<BaselineOut | null>(null)
  const [baselines, setBaselines] = useState<BaselineOut[]>([])
  const [detail, setDetail] = useState<RequirementDetail | null>(null)
  /** 选中基线（看板顶部下拉，服务端按基线过滤条目）；null = 基线未加载/项目无基线 */
  const [selectedBaseline, setSelectedBaseline] = useState<number | null>(null)
  /** 废弃确认目标（卡片/抽屉共用同一 AlertDialog）；null = 关闭 */
  const [retireTarget, setRetireTarget] = useState<RequirementOut | null>(null)
  const [retireRationale, setRetireRationale] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [acting, setActing] = useState(false)
  /** 定稿结果提示卡（SSE baseline_sealed / seal_blocked 事件驱动；dismiss 即清；
      事件由模型调 baseline_seal 工具路径触发，本页不再直触发定稿） */
  const [sealResult, setSealResult] = useState<
    | { kind: 'sealed'; versionNo: number }
    | { kind: 'blocked'; unconfirmedCount: number }
    | null
  >(null)

  const pid = props.selectedProjectId

  /** 基线列表加载：默认/纠偏选中最新基线（后端 versionNo 降序，首个即最新） */
  const loadBaselines = useCallback(() => {
    if (pid == null) return
    api
      .listBaselines(pid)
      .then((bs) => {
        setBaselines(bs)
        setSelectedBaseline((prev) =>
          prev != null && bs.some((b) => b.id === prev) ? prev : (bs[0]?.id ?? null),
        )
      })
      .catch(() => {})
  }, [pid])

  /** 看板条目 = 后端按选中基线过滤（切基线即重拉）；基线未定时不拉取 */
  const loadBoard = useCallback(() => {
    if (pid == null || selectedBaseline == null) return
    api
      .listRequirements(pid, 'active', selectedBaseline)
      .then(setRequirements)
      .catch((e) => setError(errorText(e)))
    // 置灰判定数据源：baselines/active 204 → undefined = 无 open 基线
    api
      .listBaselinesActive(pid)
      .then((b) => {
        setActiveBaseline(b ?? null)
        setHasOpenBaseline(b != null)
      })
      .catch(() => {})
  }, [pid, selectedBaseline])

  // 选中基线变化（含加载后的默认选中）→ 重新拉取条目
  useEffect(() => {
    loadBoard()
  }, [loadBoard])

  const loadRetired = useCallback(() => {
    if (pid == null) return
    api
      .listRequirements(pid, 'retired')
      .then(setRetired)
      .catch((e) => setError(errorText(e)))
  }, [pid])

  useEffect(() => {
    if (pid == null) {
      setRequirements([])
      setRetired([])
      setBaselines([])
      setSelectedBaseline(null)
      setActiveBaseline(null)
      return
    }
    // 详情是点击惰性拉取，切项目时清掉旧条目/旧详情与基线选中（加载后重置为最新基线）
    setRequirements([])
    setDetail(null)
    setSelectedBaseline(null)
    setRetireTarget(null)
    setError(null)
    loadBaselines()
    loadRetired()
    // 外部跳转卡（对话页提示卡）指定打开的条目：一次性消费
    const target = sessionStorage.getItem(openRequirementKey(pid))
    if (target != null) {
      sessionStorage.removeItem(openRequirementKey(pid))
      void openDetail(Number(target))
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pid])

  // SSE requirement_updated：看板与打开中的抽屉即时刷新（Agent 写入 / 用户动作双通道）
  // seal 结果事件：结果提示卡 + 看板刷新（模型调 baseline_seal 工具路径触发）
  useRequirementEvents(
    pid,
    () => {
      loadBaselines()
      loadBoard()
      loadRetired()
      if (detail) {
        void openDetail(detail.id)
      }
    },
    {
      onSealed(e: BaselineSealedEvent) {
        setSealResult({ kind: 'sealed', versionNo: e.versionNo })
        loadBaselines()
        loadBoard()
      },
      onSealBlocked(e: SealBlockedEvent) {
        setSealResult({ kind: 'blocked', unconfirmedCount: e.unconfirmedCount })
      },
    },
  )

  async function openDetail(rid: number) {
    if (pid == null) return
    try {
      setDetail(await api.getRequirement(pid, rid))
    } catch (e) {
      // 已删条目 404：静默收起（ retired 行本就不可点，此为竞态兜底）
      setDetail(null)
      setError(errorText(e))
    }
  }

  /** 动作统一入口：成功后刷新看板 + 同步抽屉（废弃行直接收起抽屉） */
  async function runAction(
    rid: number,
    action: 'confirm' | 'rollback' | 'retire',
    rationale?: string,
  ) {
    if (pid == null) return
    setActing(true)
    setError(null)
    try {
      const updated =
        action === 'confirm'
          ? await api.confirmRequirement(pid, rid)
          : action === 'rollback'
            ? await api.rollbackRequirement(pid, rid)
            : await api.retireRequirement(pid, rid, rationale ?? '')
      // SSE requirement_updated 会回推刷新看板；抽屉正开在这条时才同步详情，
      // 卡片按钮触发的动作不主动弹抽屉
      if (action === 'retire') {
        setDetail(null)
        setRetireTarget(null)
        loadBoard()
        loadRetired()
      } else if (detail?.id === updated.id) {
        void openDetail(updated.id)
      }
    } catch (e) {
      setError(errorText(e))
    } finally {
      setActing(false)
    }
  }

  /** 修改意见宏：写跨页传递 → 跳对话页预填（不自动发送） */
  function goModify(rid: number) {
    if (pid == null) return
    sessionStorage.setItem(
      pendingPromptKey(pid),
      `请对需求条目 #${rid} 进行修改变更，修改意见如下：\n`,
    )
    navigate('/chat')
  }

  /** 定稿条件提示卡按钮：写跨页传递 → 跳对话页输入框预填提示词（不自动发送） */
  function goChatWithPrompt(prompt: string) {
    if (pid == null) return
    sessionStorage.setItem(pendingPromptKey(pid), prompt)
    navigate('/chat')
  }

  /** 一键确认：批量确认看板全部待确认条目（逐条走幂等确认端点，失败不中断） */
  async function confirmAll() {
    if (pid == null) return
    const targets = requirements.filter((r) => r.status === 'drafted')
    if (targets.length === 0) return
    setActing(true)
    setError(null)
    const failed: string[] = []
    for (const r of targets) {
      try {
        await api.confirmRequirement(pid, r.id)
      } catch (e) {
        failed.push(`#${r.id} ${r.title}：${errorText(e)}`)
      }
    }
    setActing(false)
    loadBoard()
    if (failed.length > 0) {
      setError(`一键确认 ${failed.length}/${targets.length} 条失败：\n${failed.join('\n')}`)
    } else if (detail) {
      // 抽屉正开在被确认条目上时同步详情（SSE 也会回推，此处即时兜底）
      void openDetail(detail.id)
    }
  }

  if (pid == null) {
    return (
      <FullPage>
        <div className="flex h-full items-center justify-center px-6">
          <p className="max-w-70 text-center text-sm leading-6 text-muted-foreground">
            先在顶栏选择一个项目；需求条目由 Agent 在对话中产生。
          </p>
        </div>
      </FullPage>
    )
  }

  const boardEmpty =
    view === 'board' &&
    requirements.length === 0 &&
    baselines.length === 0

  /** 看板条目即选中基线的条目集（服务端过滤，前端不再二次筛选） */
  const visibleRequirements = requirements

  /** 空列（0 条）直接不渲染，剩余列均分宽度 */
  const columns = STATUS_COLUMNS.map(({ key, label, dot, bg }) => ({
    key,
    label,
    dot,
    bg,
    items: visibleRequirements.filter((r) => r.status === key),
  })).filter((c) => c.items.length > 0)

  /** 待确认条数（drafted 只存在于 open 基线；选中历史基线时为 0，按钮自然隐藏） */
  const draftedCount = requirements.filter((r) => r.status === 'drafted').length

  /** 定稿条件提示（ADR-015 修订）：有 open 基线、看的是当前周期（选中=活跃基线）
      且待确认条目清零 → header 提示卡引导去对话页定稿/继续加需求 */
  const sealReady =
    view === 'board' &&
    hasOpenBaseline &&
    activeBaseline != null &&
    activeBaseline.id === selectedBaseline &&
    draftedCount === 0 &&
    requirements.length > 0

  /** 基线下拉选项（后端按 versionNo 降序返回，首项即最新） */
  const baselineItems = baselines.map((b) => ({
    value: String(b.id),
    label: `基线 v${b.versionNo}`,
  }))

  return (
    <FullPage>
      <div className="flex h-full flex-col px-6 py-8">
      {error && (
        <p className="mb-4 rounded-md border border-destructive/25 bg-destructive/8 p-2 text-sm text-destructive">
          {error}
        </p>
      )}

      {/* ── 视图切换：看板三列 ⇄ 已废弃 ── */}
      <div className="mb-4 flex items-center justify-between">
        <SegmentedControl size="sm">
          <SegmentedControlItem
            data-checked={view === 'board' || undefined}
            onClick={() => setView('board')}
          >
            需求看板
          </SegmentedControlItem>
          <SegmentedControlItem
            data-checked={view === 'retired' || undefined}
            onClick={() => setView('retired')}
          >
            已废弃 {retired.length > 0 ? retired.length : ''}
          </SegmentedControlItem>
        </SegmentedControl>
        <div className="flex items-center gap-2">
          {view === 'board' && draftedCount > 0 && (
            <Button
              disabled={!hasOpenBaseline || acting}
              onClick={() => void confirmAll()}
              size="sm"
              title={
                hasOpenBaseline
                  ? `批量确认全部 ${draftedCount} 条待确认条目`
                  : '需先开新变更周期'
              }
            >
              一键确认 {draftedCount}
            </Button>
          )}
          {view === 'board' && baselines.length > 0 && (
            <Select
              items={baselineItems}
              value={selectedBaseline != null ? String(selectedBaseline) : undefined}
              onValueChange={(v) => {
                if (v != null) setSelectedBaseline(Number(v))
              }}
            >
              <SelectTrigger
                aria-label="按基线筛选"
                className="w-36 cursor-pointer"
                size="sm"
              >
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
        </div>
      </div>

      {/* ── 定稿结果提示卡（SSE baseline_sealed / seal_blocked 驱动，
          模型调 baseline_seal 工具路径触发）── */}
      {sealResult?.kind === 'sealed' && (
        <div className="mb-4 flex items-center gap-2 rounded-lg border border-dashed border-success/40 bg-success/8 px-3.5 py-2.5 text-sm">
          <CircleCheckIcon className="size-4 shrink-0 text-success" />
          <span>基线 v{sealResult.versionNo} 已定稿冻结，变更周期已闭合</span>
          <button
            className="ms-auto cursor-pointer text-muted-foreground hover:text-foreground text-xs"
            onClick={() => setSealResult(null)}
            type="button"
          >
            知道了
          </button>
        </div>
      )}
      {sealResult?.kind === 'blocked' && (
        <div className="mb-4 flex items-center gap-2 rounded-lg border border-dashed border-[color:var(--semi-violet-1)] bg-[color:var(--semi-violet-0)] px-3.5 py-2.5 text-sm">
          <CircleAlertIcon className="size-4 shrink-0 text-[color:var(--semi-violet-6)]" />
          {/* 紫卡口径与对话页 seal_blocked 一致；本页即就地确认 */}
          <span>尚有 {sealResult.unconfirmedCount} 条需求未确认，请在看板中确认后再定稿</span>
          <button
            className="ms-auto cursor-pointer text-[color:var(--semi-violet-6)] hover:text-[color:var(--semi-violet-8)] text-xs"
            onClick={() => setSealResult(null)}
            type="button"
          >
            知道了
          </button>
        </div>
      )}

      {/* ── 定稿条件提示卡（header 位，ADR-015 修订 + ADR-019 决策 1 修订）：
          待确认清零 → 引导去对话页定稿或继续加需求（按钮均预填指令不自动发送，
          "点击前往定稿"与"执行基线定稿"合并为前者）── */}
      {sealReady && (
        <div className="mb-4 flex items-center gap-2 rounded-lg border border-dashed border-success/40 bg-success/8 px-3.5 py-2.5 text-sm">
          <CircleCheckIcon className="size-4 shrink-0 text-success" />
          <span className="shrink-0">当前基线已满足定稿条件</span>
          <span className="ms-auto flex shrink-0 items-center gap-2">
            <Button onClick={() => goChatWithPrompt(SEAL_INSTRUCTION_PROMPT)} size="sm">
              执行基线定稿
            </Button>
            <Button
              onClick={() => goChatWithPrompt('我想继续补充新需求：')}
              size="sm"
              variant="outline"
            >
              继续去加需求
            </Button>
          </span>
        </div>
      )}

      {boardEmpty && (
        <div className="mb-8 max-w-xl">
          <RequirementHintCard
            actionLabel="前往对话"
            onAction={() => navigate('/chat')}
            text="还没有需求条目——在对话中描述需求，Agent 会整理成结构化条目"
          />
        </div>
      )}

      {/* ── 看板：状态机分组 + 卡片墙；占满剩余高度，内部滚动不撑高页面 ── */}
      {view === 'board' && columns.length > 0 && (
        <div className="no-scrollbar min-h-0 flex-1 overflow-x-auto pb-1">
          <div
            className="grid h-full min-w-[28rem] gap-3"
            style={{ gridTemplateColumns: `repeat(${columns.length}, minmax(0, 1fr))` }}
          >
            {columns.map(({ key, label, dot, bg, items }) => (
              <section
                key={key}
                aria-label={`${label}列，${items.length} 条`}
                className={cn(
                  'flex min-h-0 flex-col rounded-lg p-2',
                  bg == null && 'bg-muted/45',
                )}
                style={bg != null ? { backgroundColor: bg } : undefined}
              >
                <p className="mb-2 flex items-center gap-2 px-1.5 pt-0.5 pb-1.5 text-[13px] font-medium">
                  <span aria-hidden className={cn('size-2 rounded-full', dot)} />
                  {label}
                  <span className="ms-auto font-mono text-[11px] font-normal text-muted-foreground tabular-nums">
                    {items.length}
                  </span>
                </p>
                {/* 瀑布流：按分栏宽度自适应列数（~18rem/列），卡片纵向排列、分栏内纵向滚动 */}
                <MasonryColumns
                  items={items}
                  renderItem={(r) => {
                    const criteria = criteriaList(r.acceptanceCriteria)
                    return (
                      <Card
                        key={r.id}
                        render={<div className="block w-full text-left" />}
                        className="w-full gap-2 p-3 transition-shadow duration-150 hover:shadow-md"
                      >
                        {/* 点击热区只收在标题+用户故事，卡片其余区域（验收/元信息/按钮）不可点 */}
                        <div
                          className="cursor-pointer"
                          onClick={() => void openDetail(r.id)}
                        >
                          <p className="text-sm leading-5 font-bold">{r.title}</p>
                          <p className="line-clamp-4 whitespace-pre-wrap text-xs leading-5.5 text-muted-foreground">
                            {r.story}
                          </p>
                        </div>
                        {criteria.length > 0 && (
                          <div>
                            <p className="text-[11px] font-medium text-muted-foreground/80">
                              验收标准
                            </p>
                            <ul className="mt-1 space-y-1">
                              {criteria.map((item, i) => (
                                <li
                                  className="flex gap-1.5 text-xs leading-5 text-muted-foreground"
                                  key={i}
                                >
                                  <span
                                    aria-hidden
                                    className="mt-[7px] size-1.5 shrink-0 rounded-full bg-success"
                                  />
                                  <span className="min-w-0">{item}</span>
                                </li>
                              ))}
                            </ul>
                          </div>
                        )}
                        <div className="flex flex-wrap items-center gap-1.5">
                          <Badge variant="outline" className="font-mono text-[10px]">
                            v{r.version}
                          </Badge>
                          <span className="ms-auto font-mono text-[10.5px] text-muted-foreground">
                            {new Date(r.updatedAt).toLocaleDateString('zh-CN')}
                          </span>
                        </div>
                        <CardActions
                          acting={acting}
                          hasOpenBaseline={hasOpenBaseline}
                          onConfirm={(rid) => void runAction(rid, 'confirm')}
                          onModify={goModify}
                          onRetire={setRetireTarget}
                          onRollback={(rid) => void runAction(rid, 'rollback')}
                          r={r}
                        />
                      </Card>
                    )
                  }}
                />
              </section>
            ))}
          </div>
        </div>
      )}

      {view === 'board' && columns.length === 0 && selectedBaseline != null && (
        <p className="rounded-md border border-dashed border-border/70 px-2 py-6 text-center text-sm text-muted-foreground">
          该基线下暂无条目
        </p>
      )}

      {/* ── 已废弃视图：只读列表（废弃行留在原基线，跨周期对账需全量视野）── */}
      {view === 'retired' && (
        <div className="min-h-0 flex-1 space-y-2 overflow-y-auto">
          {retired.length === 0 ? (
            <p className="rounded-md border border-dashed border-border/70 px-2 py-6 text-center text-sm text-muted-foreground">
              暂无废弃条目
            </p>
          ) : (
            retired.map((r) => (
              <Card key={r.id} className="flex-row items-center gap-4 py-2.5 opacity-80">
                <span className="min-w-0 flex-1 truncate px-4 text-[13px] font-medium">
                  {r.title}
                </span>
                <Badge variant="outline" className="me-2">
                  已废弃
                </Badge>
                <span className="shrink-0 pe-4 font-mono text-[10.5px] text-muted-foreground">
                  v{r.version}
                  <span aria-hidden className="mx-1 opacity-40">/</span>
                  {formatTime(r.updatedAt)}
                </span>
              </Card>
            ))
          )}
        </div>
      )}

      {/* ── 需求详情抽屉（含操作组）── */}
      <DetailDrawer
        acting={acting}
        detail={detail}
        hasOpenBaseline={hasOpenBaseline}
        onClose={() => setDetail(null)}
        onConfirm={(rid) => void runAction(rid, 'confirm')}
        onModify={goModify}
        onOpenRetire={() => detail && setRetireTarget(detail)}
        onRollback={(rid) => void runAction(rid, 'rollback')}
      />

      {/* ── 废弃二次确认（卡片/抽屉共用）：AlertDialog + rationale 必填 ── */}
      <AlertDialog
        onOpenChange={(o) => {
          if (!o) setRetireRationale('')
        }}
        open={retireTarget != null}
      >
        <AlertDialogPopup>
          <AlertDialogHeader>
            <AlertDialogTitle>废弃需求条目？</AlertDialogTitle>
            <AlertDialogDescription>
              条目《{retireTarget?.title}》将被软删并登记到当前变更周期，需要时可在对话中重新提出。
            </AlertDialogDescription>
          </AlertDialogHeader>
          <div className="px-6 pb-2">
            <Textarea
              onChange={(e) => setRetireRationale(e.target.value)}
              placeholder="废弃理由（必填，落变更登记）"
              value={retireRationale}
            />
          </div>
          <AlertDialogFooter>
            <AlertDialogClose render={<Button variant="ghost">取消</Button>} />
            <Button
              disabled={retireRationale.trim().length === 0 || acting}
              onClick={() =>
                retireTarget &&
                void runAction(retireTarget.id, 'retire', retireRationale.trim())
              }
              variant="destructive"
            >
              确认废弃
            </Button>
          </AlertDialogFooter>
        </AlertDialogPopup>
      </AlertDialog>
      </div>
    </FullPage>
  )
}

/** 详情抽屉内的小节题 */
function SectionLabel({ children }: { children: React.ReactNode }) {
  return (
    <h3 className="mb-1.5 text-[13px] font-semibold">{children}</h3>
  )
}

/** 需求详情抽屉：story 全文 + 验收标准清单 + sources + clarifications + 操作组 */
function DetailDrawer({
  detail,
  onClose,
  hasOpenBaseline,
  acting,
  onConfirm,
  onRollback,
  onOpenRetire,
  onModify,
}: {
  detail: RequirementDetail | null
  onClose(): void
  /** 无 open 基线 → 全部动作置灰（tooltip 引导开新周期） */
  hasOpenBaseline: boolean
  acting: boolean
  onConfirm(rid: number): void
  onRollback(rid: number): void
  onOpenRetire(): void
  onModify(rid: number): void
}) {
  const isBaselined = detail?.status === 'baselined'

  return (
    <Drawer position="right" open={detail != null} onOpenChange={(o) => !o && onClose()}>
      <DrawerPortal>
        <DrawerBackdrop />
        <DrawerViewport position="right">
          <DrawerPopup className="w-[60%] max-w-none">
            {detail && (
              <div className="flex h-full flex-col">
                <DrawerHeader>
                  <DrawerTitle>{detail.title}</DrawerTitle>
                  <DrawerDescription>
                    <span className="font-mono text-xs">v{detail.version}</span>
                    <span aria-hidden className="mx-1.5 opacity-40">/</span>
                    {detail.status}
                    <span aria-hidden className="mx-1.5 opacity-40">/</span>
                    更新于 {formatTime(detail.updatedAt)}
                  </DrawerDescription>
                </DrawerHeader>
                <DrawerPanel className="min-h-0 flex-1 overflow-y-auto">
                  <div className="space-y-5 pb-4">
                    <section>
                      <SectionLabel>用户故事</SectionLabel>
                      <p className="whitespace-pre-wrap text-sm leading-6.5">{detail.story}</p>
                    </section>
                    <section>
                      <SectionLabel>验收标准</SectionLabel>
                      <JsonChecklist value={detail.acceptanceCriteria} />
                    </section>
                    <Separator />
                    <section>
                      <SectionLabel>来源（追溯链）</SectionLabel>
                      {detail.sources.length === 0 ? (
                        <p className="text-xs text-muted-foreground">无</p>
                      ) : (
                        <table className="w-full text-xs">
                          <thead>
                            <tr className="text-left text-muted-foreground">
                              <th className="py-1 pe-2 font-medium">类型</th>
                              <th className="py-1 pe-2 font-medium">引用 ID</th>
                              <th className="py-1 font-medium">摘录</th>
                            </tr>
                          </thead>
                          <tbody>
                            {detail.sources.map((s) => (
                              <tr key={s.id} className="border-t align-top">
                                <td className="py-1.5 pe-2">{s.kind}</td>
                                <td className="py-1.5 pe-2 font-mono">{s.refId}</td>
                                <td className="py-1.5">{s.quote ?? '—'}</td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      )}
                    </section>
                    <section>
                      <SectionLabel>澄清问答</SectionLabel>
                      {detail.clarifications.length === 0 ? (
                        <p className="text-xs text-muted-foreground">无</p>
                      ) : (
                        <div className="space-y-2">
                          {detail.clarifications.map((c) => (
                            <div key={c.id} className="rounded-md bg-muted/60 p-2.5 text-sm">
                              <p className="leading-6">{c.question}</p>
                              <p className="mt-1 leading-6 text-muted-foreground">
                                答：{c.answer ?? '（未回答）'}
                              </p>
                              <p className="mt-1 font-mono text-[11px] text-muted-foreground/80">
                                {c.status}
                                <span aria-hidden className="mx-1 opacity-40">/</span>
                                {formatTime(c.createdAt)}
                              </p>
                            </div>
                          ))}
                        </div>
                      )}
                    </section>
                  </div>
                </DrawerPanel>
                {/* ── 操作组沉底：baselined 无操作组（终态禁写）── */}
                <div className="border-t p-3">
                  {isBaselined ? (
                    <p className="rounded-md bg-muted/60 px-3 py-2 text-xs text-muted-foreground">
                      已归档，不可变更；变更请经对话开新变更周期。
                    </p>
                  ) : (
                    <ActionRow
                      acting={acting}
                      detail={detail}
                      hasOpenBaseline={hasOpenBaseline}
                      onConfirm={onConfirm}
                      onModify={onModify}
                      onOpenRetire={onOpenRetire}
                      onRollback={onRollback}
                    />
                  )}
                </div>
              </div>
            )}
          </DrawerPopup>
        </DrawerViewport>
      </DrawerPortal>
    </Drawer>
  )
}

/** 瀑布流卡片墙：列数按容器宽度自适应（目标卡宽 ~18rem，上限 4 列），
 *  条目轮转分到各列、列内纵向排列；整体在容器内纵向滚动。
 *  不用 CSS columns——固定高度下多列会横向溢出加列而非纵向滚动。 */
function MasonryColumns<T>({
  items,
  renderItem,
}: {
  items: T[]
  renderItem(item: T, index: number): React.ReactNode
}) {
  const ref = useRef<HTMLDivElement | null>(null)
  const [cols, setCols] = useState(1)

  useEffect(() => {
    const el = ref.current
    if (el == null) return
    const ro = new ResizeObserver(() => {
      const col = 288 // 18rem 目标卡宽
      const gap = 16 // 1rem 列间距
      setCols(Math.max(1, Math.min(4, Math.floor((el.clientWidth + gap) / (col + gap)))))
    })
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  const buckets: T[][] = Array.from({ length: cols }, () => [])
  items.forEach((item, i) => buckets[i % cols].push(item))

  return (
    <div className="no-scrollbar min-h-0 flex-1 overflow-y-auto" ref={ref}>
      <div className="flex items-start gap-4">
        {buckets.map((bucket, ci) => (
          <div className="flex min-w-0 flex-1 flex-col gap-4" key={ci}>
            {bucket.map((item, i) => renderItem(item, i))}
          </div>
        ))}
      </div>
    </div>
  )
}

/** 卡片内联操作行：按状态给动作组（baselined 终态不渲染）；点击不冒泡到卡片开抽屉 */
function CardActions({
  r,
  hasOpenBaseline,
  acting,
  onConfirm,
  onRollback,
  onModify,
  onRetire,
}: {
  r: RequirementOut
  hasOpenBaseline: boolean
  acting: boolean
  onConfirm(rid: number): void
  onRollback(rid: number): void
  onModify(rid: number): void
  onRetire(r: RequirementOut): void
}) {
  if (r.status === 'baselined') return null
  const disabled = !hasOpenBaseline || acting
  return (
    <div className="flex flex-wrap justify-end gap-2 border-t border-border/60 pt-2">
      {r.status === 'drafted' && (
        <Button disabled={disabled} onClick={() => onConfirm(r.id)} size="sm">
          标记确认
        </Button>
      )}
      {r.status === 'confirmed' && (
        <Button
          disabled={disabled}
          onClick={() => onRollback(r.id)}
          size="sm"
          variant="outline"
        >
          回退待确认
        </Button>
      )}
      <Button disabled={disabled} onClick={() => onModify(r.id)} size="sm" variant="outline">
        修改意见
      </Button>
      <Button
        disabled={disabled}
        onClick={() => onRetire(r)}
        size="sm"
        variant="destructive-outline"
      >
        废弃
      </Button>
    </div>
  )
}

/** 操作按钮行（drafted / confirmed 两态各一组；无 open 基线整体置灰 + tooltip） */
function ActionRow({
  detail,
  hasOpenBaseline,
  acting,
  onConfirm,
  onRollback,
  onModify,
  onOpenRetire,
}: {
  detail: RequirementDetail
  hasOpenBaseline: boolean
  acting: boolean
  onConfirm(rid: number): void
  onRollback(rid: number): void
  onModify(rid: number): void
  onOpenRetire(): void
}) {
  const disabled = !hasOpenBaseline || acting
  const wrap = (node: React.ReactNode) =>
    hasOpenBaseline ? (
      node
    ) : (
      <Tooltip>
        <TooltipTrigger render={node as never} />
        <TooltipPopup>需先开新变更周期</TooltipPopup>
      </Tooltip>
    )

  return (
    <section className="flex flex-wrap justify-end gap-2">
      {detail.status === 'drafted' &&
        wrap(
          <Button
            disabled={disabled}
            onClick={() => onConfirm(detail.id)}
            size="sm"
            variant="default"
          >
            标记确认
          </Button>,
        )}
      {detail.status === 'confirmed' &&
        wrap(
          <Button
            disabled={disabled}
            onClick={() => onRollback(detail.id)}
            size="sm"
            variant="outline"
          >
            回退待确认
          </Button>,
        )}
      {wrap(
        <Button disabled={disabled} onClick={() => onModify(detail.id)} size="sm" variant="outline">
          修改意见
        </Button>,
      )}
      {wrap(
        <Button
          disabled={disabled}
          onClick={onOpenRetire}
          size="sm"
          variant="destructive-outline"
        >
          废弃
        </Button>,
      )}
    </section>
  )
}

// ── JSON 值的结构化渲染（解析失败兜底格式化 JSON）──
/** 验收标准：JSON 数组 → 清单；其他形状兜底格式化 JSON */
function JsonChecklist({ value }: { value: unknown }) {
  if (Array.isArray(value) && value.length > 0) {
    return (
      <ul className="space-y-1.5 text-sm leading-6">
        {value.map((item, i) => (
          <li className="flex gap-2" key={i}>
            <span aria-hidden className="mt-[9px] size-1.5 shrink-0 rounded-full bg-success" />
            <span className="min-w-0">
              {typeof item === 'string' ? item : JSON.stringify(item)}
            </span>
          </li>
        ))}
      </ul>
    )
  }
  return <FallbackJson value={value} />
}

/** 兜底：格式化 JSON（防御形状漂移） */
function FallbackJson({ value }: { value: unknown }) {
  let text: string
  try {
    text = JSON.stringify(value, null, 2)
  } catch {
    text = String(value)
  }
  return (
    <pre className="overflow-x-auto rounded-md bg-code p-2.5 font-mono text-xs">
      {text}
    </pre>
  )
}
