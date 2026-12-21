# 步骤 07：项目管理页

> 文件：`frontend/src/pages/ProjectsPage.tsx`
> 依赖：[步骤 02](./02-types-api-client.md)（api / ProjectOut）

---

## 目标

项目列表 + multipart 创建表单（名称 / 描述 / 多附件），创建成功刷新列表并通知 App 选中。

## 模块结构

```
frontend/src/pages/
└── ProjectsPage.tsx
```

## 核心定义

```tsx
interface ProjectsPageProps {
  selectedProjectId: number | null;
  onSelectProject(id: number): void;          // 创建成功 / 列表点选时上报 App
  onGoChat(id: number): void;                 // "去对话"快捷入口（App 切到 chat 页）
}

function ProjectsPage(props): ReactElement {
  // 列表：api.listProjects（createdAt 降序），卡片含 name / description / 时间
  // 创建表单（coss dialog 或内联卡片）：
  //   name（必填）/ description（可选）/ attachments（input file multiple，任意类型）
  //   提交 → api.createProject（FormData：name / description / attachments 逐个 append）
  //   成功 → 清表单、刷新列表、onSelectProject(newId)
  // 失败：展示后端错误 message（如 name 为空 400）
}
```

## 调用关系

```
ProjectsPage ──► api.listProjects / api.createProject ──► /api/projects（multipart）
             └──► App（onSelectProject / onGoChat）
```

## 设计要点

1. **multipart 手拼 FormData**：与 gateway 解析字段名对齐（name / description / attachments[]），浏览器自动设 boundary，不手写 Content-Type
2. **创建即选中**：建完项目直接选中并提示"去对话"，缩短建项目→发消息的路径——这是调试主链路
3. **附件类型不白名单限制前端**：解析器白名单是后端职责（ADR-006），前端透传文件，解析失败由对话流中的工具错误呈现
