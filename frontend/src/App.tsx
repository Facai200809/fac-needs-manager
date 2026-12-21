//! 应用壳：状态容器 + 路由出口
//!
//! - 页面切换从 state（旧 ADR-008）改为 React Router 嵌套路由：
//!   AppLayout 是布局路由（header + Outlet），chat / requirements / settings 为子路由
//! - 本文件只持有全局状态：选中项目、项目列表、新建对话框
//! - 创建即选中并跳对话：缩短建项目→发消息的主链路

import { useEffect, useState } from 'react'
import { Navigate, Route, Routes, useNavigate } from 'react-router-dom'
import { api } from '@/api'
import AppLayout from '@/components/AppLayout'
import { CreateProjectDialog } from '@/components/CreateProjectDialog'
import ChatPage from '@/pages/ChatPage'
import LlmPage from '@/pages/LlmPage'
import PrototypePage from '@/pages/PrototypePage'
import ProjectsPage from '@/pages/ProjectsPage'
import RequirementsPage from '@/pages/RequirementsPage'
import SettingsPage from '@/pages/SettingsPage'
import type { ProjectOut } from '@/types'

export default function App() {
  const navigate = useNavigate()
  const [selectedProjectId, setSelectedProjectId] = useState<number | null>(null)
  const [projects, setProjects] = useState<ProjectOut[]>([])
  const [createOpen, setCreateOpen] = useState(false)

  /** 拉取项目列表并同步壳状态；选中项被删后回退到首个项目 */
  function refreshProjects() {
    api.listProjects().then((ps) => {
      setProjects(ps)
      setSelectedProjectId((cur) =>
        cur != null && ps.some((p) => p.id === cur) ? cur : (ps[0]?.id ?? null),
      )
    }).catch(() => {})
  }

  useEffect(() => {
    refreshProjects()
  }, [])

  return (
    <>
      <Routes>
        {/* 布局路由：AppLayout 渲染 header + <Outlet/>（接 pages） */}
        <Route
          element={
            <AppLayout
              projects={projects}
              selectedProjectId={selectedProjectId}
              onSelectProject={setSelectedProjectId}
              onCreateProject={() => setCreateOpen(true)}
              onRefreshProjects={refreshProjects}
            />
          }
        >
          <Route index element={<Navigate to="/chat" replace />} />
          <Route
            path="chat"
            element={<ChatPage selectedProjectId={selectedProjectId} />}
          />
          <Route
            path="requirements"
            element={<RequirementsPage selectedProjectId={selectedProjectId} />}
          />
          <Route
            path="prototype"
            element={<PrototypePage selectedProjectId={selectedProjectId} />}
          />
          {/* 设置：嵌套分栏（LLM 配置/项目管理为其中一栏），栏内再走 Outlet */}
          <Route path="settings" element={<SettingsPage />}>
            <Route index element={<Navigate to="llm" replace />} />
            <Route path="llm" element={<LlmPage />} />
            <Route path="projects" element={<ProjectsPage />} />
          </Route>
          <Route path="*" element={<Navigate to="/chat" replace />} />
        </Route>
      </Routes>

      <CreateProjectDialog
        open={createOpen}
        onOpenChange={setCreateOpen}
        onCreated={(p) => {
          setSelectedProjectId(p.id)
          navigate('/chat') // 创建即选中并进对话
          api.listProjects().then(setProjects).catch(() => {})
        }}
      />
    </>
  )
}
