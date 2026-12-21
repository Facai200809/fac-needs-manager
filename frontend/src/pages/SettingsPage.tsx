//! 设置页：AsidePage 版式——左侧设置分栏卡片 + 右侧栏内容（嵌套 <Outlet/>）
//!
//! 分栏即子路由（/settings/llm 等），新增设置栏 = 加一条 NAV + App 壳注册子路由。
//! 当前分栏：LLM 配置（provider/model 双表管理）、项目管理（项目 CRUD）。

import { NavLink, Outlet, useOutletContext } from 'react-router-dom'
import AsidePage from '@/components/AsidePage'
import type { OutletCtx } from '@/components/AppLayout'
import { Cpu, FolderKanban } from 'lucide-react'

/** 设置分栏：与 App 壳的 settings 子路由一一对应 */
const SETTINGS_NAV = [
  { to: '/settings/llm', label: 'LLM 配置', icon: Cpu },
  { to: '/settings/projects', label: '项目管理', icon: FolderKanban },
] as const

export default function SettingsPage() {
  // 嵌套 Outlet 不自动继承父级 context，转发 App 壳的项目状态给子页面
  const ctx = useOutletContext<OutletCtx>()
  return (
    <AsidePage
      aside={
        <nav aria-label="设置分栏" className="flex h-full flex-col gap-1 p-3">
          <p className="px-2 py-2 text-xs font-medium tracking-wide text-muted-foreground">
            设置
          </p>
          {SETTINGS_NAV.map(({ to, label, icon: Icon }) => (
            <NavLink
              key={to}
              to={to}
              className={({ isActive }) =>
                `flex items-center gap-2 rounded-md px-2.5 py-2 text-sm transition-colors duration-150 ${
                  isActive
                    ? 'bg-accent font-medium text-foreground'
                    : 'text-muted-foreground hover:bg-accent/50 hover:text-foreground'
                }`
              }
            >
              <Icon className="size-4" />
              {label}
            </NavLink>
          ))}
        </nav>
      }
    >
      <Outlet context={ctx} />
    </AsidePage>
  )
}
