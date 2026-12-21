//! AppLayout：应用壳布局组件（Codex/Trae 式布局，2026-12 二次返工）
//!
//! 从 App.tsx 抽出的纯布局：顶部全局无缝 header——左侧「新建项目 + 项目下拉」，
//! 右侧图标+文字导航（对话 / 需求看板 / 设置），无卡片无底色；下方是全局 bg
//! 底色上的页面区（<Outlet/>，卡片由各页面经 FullPage / AsidePage 自组）。
//!
//! - 布局不持有业务状态：项目列表/选中经 props 注入；页面切换走 React Router
//! - nav 高亮按当前 pathname 判定，跳转用 useNavigate
//! - 卡片间距统一 gap-4（header、页面边缘、多卡片之间一致）

import { Outlet, useLocation, useNavigate } from 'react-router-dom'
import { MessageSquare, Plus, Settings2, Shapes, SquareKanban } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import type { ProjectOut } from '@/types'

/** 项目 tag 深色盘：Semi 色卡 6 档（变量定义在 index.css --semi-*） */
const TAG_COLORS = [
  "pink",
  "purple",
  "violet",
  "indigo",
  "cyan",
  "teal",
  "lime",
  "yellow",
  "amber",
  "orange",
] as const

const tagColorForBg = (id: number) => `var(--semi-${TAG_COLORS[id % TAG_COLORS.length]}-1)`

const tagColorForText = (id: number) => `var(--semi-${TAG_COLORS[id % TAG_COLORS.length]}-6)`

export interface AppLayoutProps {
  projects: ProjectOut[]
  selectedProjectId: number | null
  onSelectProject(id: number): void
  /** 顶栏"新建项目"按钮触发（对话框与创建后行为由 App 壳持有） */
  onCreateProject(): void
  /** 项目列表刷新（子页面经 Outlet context 拿到，增删改后同步壳状态） */
  onRefreshProjects(): void
}

/** Outlet context：项目列表与刷新由 App 壳统一持有，子页面按需消费 */
export interface OutletCtx {
  projects: ProjectOut[]
  refreshProjects(): void
}

/** 顶栏导航项：路由 path 与图标文案绑定一处 */
const NAV_ITEMS = [
  { path: '/chat', label: '对话', icon: MessageSquare },
  { path: '/requirements', label: '需求看板', icon: SquareKanban },
  { path: '/prototype', label: '产品原型', icon: Shapes },
  { path: '/settings', label: '设置', icon: Settings2 },
] as const

export default function AppLayout(props: AppLayoutProps) {
  const navigate = useNavigate()
  const { pathname } = useLocation()

  const selectedProject = props.projects.find(
    (p) => p.id === props.selectedProjectId,
  )
  const tagColor = selectedProject != null ? tagColorForText(selectedProject?.id) : null

  return (
    <div className="flex h-screen flex-col bg-background text-foreground">
      {/* ── 全局 header（白底 + 下缘阴影）：左（新建 + 项目下拉） 右（页面导航）── */}
      <header className="flex items-center gap-2 bg-card px-4 py-2.5 shadow-xs/5">

        <Select
          disabled={props.projects.length === 0}
          items={props.projects.map((p) => ({ value: String(p.id), label: p.name }))}
          value={props.selectedProjectId != null ? String(props.selectedProjectId) : null}
          onValueChange={(v) => {
            if (v != null) props.onSelectProject(Number(v))
          }}
        >
          {/* 扁平 tag 版 trigger：无边框无阴影无图标，只留底色 */}
          <SelectTrigger
            aria-label="选择项目"
            style={selectedProject?.id ? { backgroundColor: tagColorForBg(selectedProject?.id) } : undefined}
            className="w-48 cursor-pointer border-0 px-1 bg-muted/70 shadow-none before:hidden hover:bg-muted focus-visible:border-transparent focus-visible:ring-2 aria-invalid:border-transparent [&_[data-slot=select-icon]]:hidden"
          >
            {selectedProject != null ? (
              <span className="flex w-full justify-center min-w-0 flex-1 items-center justify-between">
                {/* 首字 avatar：圆角矩形深色底 + 白字 */}
                {/* <span
                  className="flex size-4 shrink-0 items-center justify-center rounded-xs text-xs font-semibold text-white"
                  style={{ backgroundColor: tagColor ?? undefined }}
                >
                  {selectedProject.name.trim().charAt(0)}
                </span> */}
                {/* 项目名：字色与 avatar 底色一致 */}
                <SelectValue
                  className="truncate font-medium"
                  style={{ color: tagColor ?? undefined, textAlign: 'center' }}
                />
              </span>
            ) : (
              <SelectValue
                placeholder={props.projects.length === 0 ? '先新建项目' : '选择项目'}
              />
            )}
          </SelectTrigger>
          <SelectPopup>
            {props.projects.map((p) => (
              <SelectItem key={p.id} value={String(p.id)}>
                {p.name}
              </SelectItem>
            ))}
          </SelectPopup>
        </Select>

        <Button size="icon" variant='secondary' onClick={props.onCreateProject}>
          <Plus />
        </Button>


        <div className="ms-auto flex items-center gap-2">
          {NAV_ITEMS.map(({ path, label, icon: Icon }) => (
            <Button
              key={path}
              onClick={() => navigate(path)}
              variant={pathname.startsWith(path) ? 'default' : 'secondary'}
            >
              <Icon />
              {label}
            </Button>
          ))}
        </div>
      </header>

      {/* ── 全局底色上的页面区：卡片由页面经 FullPage / AsidePage 自组
          （与 header、页面边缘、多卡片间距统一 gap-4）── */}
      <div className="flex min-h-0 flex-1 gap-4 px-4 pb-4 pt-4">
        <Outlet
          context={
            {
              projects: props.projects,
              refreshProjects: props.onRefreshProjects,
            } satisfies OutletCtx
          }
        />
      </div>
    </div>
  )
}
