# 步骤 03：gateway 原型 API（触发 + 目录级预览）

> 文件：`src/gateway/api/prototype.rs`（新）· `src/gateway/mod.rs`（路由）
> 依赖：步骤 01（find_prototype）、步骤 02（JobKind/DTO）

---

## 目标

两个端点：POST /api/projects/{id}/prototype 触发入队；GET /api/projects/{id}/artifacts/{aid}/preview/{*path} 目录级静态预览（iframe 直嵌）。

---

## 模块结构

```
src/gateway/
├── api/prototype.rs   [新] generate_prototype + preview_artifact_dir
└── mod.rs             [改] 两路由注册
```

---

## 核心定义

```rust
// POST /api/projects/{id}/prototype
// 校验链：项目存在（404）→ baselineId 解析（缺省 = 最新 sealed 基线，无 sealed → 400
//        no_sealed_baseline；显式指定但非本项目 sealed 基线 → 400 invalid_baseline）
// → 入队 JobKind::Prototype（payload { baselineId, instruction }，经 queue trait 唯一出口）
// → 202 PrototypeGenerateAck；重复触发不拒（覆盖语义）
pub async fn generate_prototype(/* State + Path + Json<PrototypeGenerateIn> */)
    -> Result<(StatusCode, Json<PrototypeGenerateAck>), (StatusCode, String)> { /* 占位 */ }

// GET /api/projects/{id}/artifacts/{aid}/preview/{*path}
// ① artifact 行存在且属项目且 artifact_type=prototype（否则 404）
// ② 预览根 = relative_path 的父目录（入口 index.html 约定）；{*path} 缺省 index.html
// ③ 全路径 = 父目录/{*path}，WorkspaceFs 前缀校验（穿越/越界 → 404）
// ④ WorkspaceFs 读 bytes；扩展名 MIME 映射（html/css/js/svg/png/jpg/json/woff2/…，未知 → octet-stream）
// ⑤ 返回 bytes + Content-Type（html 带 charset=utf-8；无 Content-Disposition attachment）
pub async fn preview_artifact_dir(/* State + Path<(i64, i64, String)> */)
    -> Result<Response, (StatusCode, String)> { /* 占位 */ }
```

路由注册（mod.rs）：

```rust
"/api/projects/{id}/prototype"          post(api::prototype::generate_prototype)
"/api/projects/{id}/artifacts/{aid}/preview/{*path}" get(api::prototype::preview_artifact_dir)
```

### 前端落地清单（本步骤随附，代码见步骤 07）

| 改动 | 内容 |
|------|------|
| lib/api.ts · types.ts | generatePrototype(id, body?)、PrototypeGenerateIn/Ack 类型；无新 SSE 事件类型 |
| AppLayout.tsx | NAV_ITEMS 插 `{ path: '/prototype', label: '产品原型', icon: … }`（需求看板与设置之间） |
| App.tsx | 路由 `<Route path="prototype" element={<PrototypePage …/>} />` |
| pages/PrototypePage.tsx | 见步骤 07 |

---

## 设计要点

1. 触发端点不做"已有原型在生成中"的互斥——覆盖语义下重复生成合法，队列 claim 同项目互斥（queue trait）天然保证同项目任务串行，后触发排队
2. 预览不用 axum ServeDir：domain-extra-rule §2 红线（gateway 禁散落 fs 直调），逐文件读 bytes 走 WorkspaceFs 才有统一前缀校验与项目隔离
3. 预览端点复用 artifacts/{aid} 定位——前端从 artifacts 列表拿 prototype 行 id 即可拼 URL，无需新的原型专用查询端点
4. instruction 入参 v1 恒不传（前端不提供输入框），透传 None 进 payload——字段存在即占位达成
