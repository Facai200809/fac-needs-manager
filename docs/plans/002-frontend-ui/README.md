# 002-frontend-ui：前端调试界面（React + TS + Vite + coss）

> 决策依据：ADR-008（frontend/ 子目录、coss + Tailwind v4、独立 dev server 代理 /api）
> API 契约：spec/api-contract.md + src/shared/schema/api.rs（camelCase DTO）

## 目标

为已完成的 Rust 后端（gateway:8080）建一个可视化调试前端：对话（SSE 流式 + HITL 挂起问答）、项目管理（multipart 附件）、LLM 配置（双表）、需求看板 + 基线。

**验证命令**：`cd frontend && npm run build && npx tsc --noEmit`（编译零错误）+ 浏览器全链路实测（见 10-acceptance）。

## 架构总览

```
frontend/
├── vite.config.ts              # react + tailwindv4 插件；server.proxy /api → localhost:8080
├── index.html
├── src/
│   ├── main.tsx                # 入口，挂载 App
│   ├── App.tsx                 # 壳：顶部导航 tab + 选中项目上下文（四页共享）
│   ├── index.css               # Tailwind 入口 + coss 主题变量
│   ├── types.ts                # 领域类型：DTO 镜像 api.rs / ContentBlock / SSE payload
│   ├── api.ts                  # REST client：fetch 封装 + 各端点函数（含 multipart）
│   ├── hooks/
│   │   └── useProjectStream.ts # SSE hook：回放 + 实时事件 → 对话状态机
│   ├── components/
│   │   ├── MessageBlocks.tsx   # ContentBlock[] 渲染（text/reasoning/toolUse/toolResult）
│   │   ├── SuspendCard.tsx     # 挂起问答卡片（questions/options + 答复提交）
│   │   └── ui/                 # coss 组件（button/input/dialog/table/...，经 coss registry 安装）
│   └── pages/
│       ├── ChatPage.tsx        # ① 对话界面（核心）
│       ├── ProjectsPage.tsx    # ② 项目管理
│       ├── LlmPage.tsx         # ③ LLM 配置
│       └── RequirementsPage.tsx# ④ 需求看板 + 基线
```

依赖方向：pages → components / hooks / api / types；hooks → api / types。无反向、无跨页互引。

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|---------|------|
| 01 | 01-build-base.md | Tailwind v4 + coss 初始化、vite 代理、App 壳导航 | - |
| 02 | 02-types-api-client.md | types.ts（DTO/ContentBlock/SSE payload）+ api.ts | 01 |
| 03 | 03-sse-hook.md | useProjectStream：七种事件 → 对话状态机 | 02 |
| 04 | 04-message-blocks.md | ContentBlock 渲染组件 | 02 |
| 05 | 05-chat-page.md | 对话页组装（侧栏 + 消息流 + 输入 + 流式气泡） | 03, 04 |
| 06 | 06-suspend-card.md | 挂起问答卡片 + 答复提交 | 02（并入 05 使用） |
| 07 | 07-projects-page.md | 项目管理页（列表 + multipart 创建） | 02 |
| 08 | 08-llm-page.md | LLM 配置页（provider/model 双表 CRUD） | 02 |
| 09 | 09-requirements-page.md | 需求看板 + 基线 + 详情抽屉 | 02 |
| 10 | 10-acceptance.md | 端到端验收 + spec/api-contract 补录 /api/llm + 入库 | 全部 |

## 依赖关系图

```
01 ──► 02 ──┬──► 03 ──┬──► 05（对话页组装，核心）
            │         └──► 06（挂起卡片，被 05 引用）
            ├──► 04 ──────► 05
            ├──► 07 ┐
            ├──► 08 ├─（三页与 03~06 可并行）
            └──► 09 ┘
            全部 ──► 10（验收）
```

## 约定（继承 coding-rule.md 精神，前端适配）

- **类型对齐**：types.ts 字段名与 `src/shared/schema/api.rs` serde camelCase 一一对应；ContentBlock 对齐 `src/shared/schema/chat.rs`（tag = "type"，snake_case 变体）
- **API 契约**：所有端点行为以 spec/api-contract.md 为准；发现契约缺失（/api/llm）在步骤 10 补录
- **组件优先级（AGENTS.md 红线纪律，前端实现必须遵守）**：
  1. 第一顺位：复用项目已有组件（`frontend/src/components/ui/` 已装的 coss 组件）
  2. 第二顺位：调用 devl 相关工具 / skill 查询可复用组件
  3. 第三顺位：调用 coss 相关工具 / skill 查询可复用组件
  4. 以上都找不到可用的：先考虑用能找到的改造，**最后**才考虑自造轮子
  - 判定"找不到可用"要有依据（查过什么、为什么不适用），不得跳过查询直接手写
- **参考组件（devl registry，shadcn 兼容，`npx shadcn@latest add <url>` 安装）**：
  用户指定的高质量组件，实现对应页面时**必须对照评估**——用得上的一定要用，用不上的不硬塞；用与不用的取舍由实现者判定，但需能说明理由：

  | 组件 | 安装源 | 与本计划的潜在落点 |
  |------|--------|------------------|
  | prompt-bar | `https://devl.dev/r/prompt-bar.json` | 对话页输入区（步骤 05） |
  | streamed-reply | `https://devl.dev/r/streamed-reply.json` | 流式气泡渲染（步骤 05，配合 useProjectStream streamingText） |
  | footnoted-answer | `https://devl.dev/r/footnoted-answer.json` | 答案带引用脚注的渲染（步骤 04/05，若消息含来源引用） |
  | fill-in-prompts | `https://devl.dev/r/fill-in-prompts.json` | 挂起问答快捷选项交互（步骤 06，可选） |
  | working-out-loud | `https://devl.dev/r/working-out-loud.json` | reasoning / 工具执行过程展示（步骤 04） |
  | kanban-board | `https://devl.dev/r/kanban-board.json` | 需求看板分列视图（步骤 09） |
- **复用决策记录**：02 步骤 DTO 类型直接镜像后端 schema（无相近实现，新建合理）；不自建状态库（useReducer + useState 够用）
- **注释中文**、说明"为什么"；命名 TS 惯例（camelCase 变量 / PascalCase 类型与组件）
- **前端本期不入 facai-selfcheck**（pipeline.config.yaml 未覆盖 frontend/）；验收以 tsc + build + 浏览器实测为准
- coss / Tailwind 具体安装命令以加载 coss skill 时的引导为准，本计划只锁定选型与文件布局
