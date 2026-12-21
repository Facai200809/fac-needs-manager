# 步骤 01：构建基座（Tailwind v4 + coss + 代理 + App 壳）

> 文件：`frontend/vite.config.ts` · `frontend/src/index.css` · `frontend/src/main.tsx` · `frontend/src/App.tsx`
> 依赖：无（frontend/ 脚手架已由 `npm create vite` react-ts 模板建好）

---

## 目标

装好 Tailwind v4 + coss，配好 /api 代理，搭出四页导航壳。完成后 dev server 可启动，四页 tab 可切换（空页）。

## 模块结构

```
frontend/
├── vite.config.ts        # 改：加 tailwindcss 插件 + server.proxy
├── src/
│   ├── index.css         # 改：@import "tailwindcss" + coss 主题变量
│   ├── main.tsx          # 改：引 index.css，渲染 App
│   ├── App.tsx           # 重写：导航壳
│   └── components/ui/    # 新建：coss registry 安装的组件落点
```

## 核心定义

```tsx
// vite.config.ts（伪代码，锁定配置面）
export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    proxy: { "/api": { target: "http://localhost:8080", changeOrigin: true } },
    // SSE 代理：确保 EventSource 经 vite 转发不断流（如需，配 ws:false / 缓冲关闭按实测定）
  },
})

// App.tsx（伪代码）
type Page = "chat" | "projects" | "llm" | "requirements";

function App() {
  const [page, setPage] = useState<Page>("chat");
  const [selectedProjectId, setSelectedProjectId] = useState<number | null>(null);
  // 渲染：顶部导航（coss Tabs 或 SegmentedControl，四项）+ 按页分发
  // 选中项目上下文：selectedProjectId + setSelectedProjectId 下发给 Chat / Requirements 页
}
```

## 调用关系

```
main.tsx ──► App ──► page state ──► ChatPage / ProjectsPage / LlmPage / RequirementsPage（本步先占位空壳）
                 └──► selectedProjectId（全局选中项目，Chat 与 Requirements 共享）
```

## 设计要点

1. **选中的项目作为 App 级状态**而非页面私有：对话页从项目列表选项目，看板页跟随同一选中项，避免两处重复维护
2. **不用路由库**（ADR-008）：页面切换就是 state，四页规模不需要 URL 语义
3. **coss 组件按需安装**：本步只装导航所需（tabs/button），其余页面步骤用到再装；具体安装命令以 coss skill 引导为准
4. **SSE 代理需实测**：vite dev proxy 对 EventSource 默认透传即可，若出现缓冲卡流，在 proxy 配置里关闭压缩/缓冲——列入步骤 10 验收项
