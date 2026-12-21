# 步骤 3：gateway 产物 API + SSE 事件

> 文件：`src/gateway/api/artifacts.rs`、`src/gateway/mod.rs`、`src/shared/events.rs`
> 依赖：[步骤 2](./02-artifact-domain.md)

---

## 目标

产物列表（按类型分组）+ 预览文件流接口；登记/覆盖后 SSE 推送驱动前端增量。

---

## 模块结构

```
src/gateway/api/artifacts.rs    [新]
src/gateway/mod.rs              [改] 路由
src/shared/events.rs            [改] EV_ARTIFACT_UPDATED
```

---

## 核心定义

```rust
// ── events.rs ────────────────────────────────────────────────────────
pub const EV_ARTIFACT_UPDATED: &str = "artifact_updated";
// payload: { artifactId, artifactType, typeLabel, baselineId, versionNo, action: "registered"|"overwritten" }
// notify 点：artifact_domain::register_artifact 成功后调用（模块内聚，gateway 不重复发）

// ── gateway/api/artifacts.rs ─────────────────────────────────────────
// GET /api/projects/{id}/artifacts
//   → Json<Vec<ArtifactOut>>（updated_at 降序；前端按 artifactType 分组渲染手风琴）
//
// GET /api/projects/{id}/artifacts/{aid}/file
//   → 预览文件流：
//     查登记行（404 兜底）→ read_artifact_file(ws, relative_path)
//     → 响应头 Content-Type 按扩展名推断（md→text/markdown; docx/pdf/xlsx→对应 MIME; 其他→application/octet-stream）
//     → Content-Disposition: inline
// 只读；路径必须来自登记行（禁止前端传任意路径——预览无路径穿越面）

// ── gateway/mod.rs ───────────────────────────────────────────────────
// .route("/api/projects/{id}/artifacts", get(api::artifacts::list_artifacts))
// .route("/api/projects/{id}/artifacts/{aid}/file", get(api::artifacts::get_artifact_file))
```

---

## 调用关系

```
前端 ─ GET /artifacts ──────► list_artifacts（首屏）
      GET /artifacts/{id}/file ─► read_artifact_file ─► WorkspaceFs ─► 文件流
工具登记成功 ─► notify_event(EV_ARTIFACT_UPDATED) ─► PG LISTEN ─► gateway SSE ─► 前端增量
```

---

## 设计要点

1. **SSE 推送内聚在领域服务**：与问卷的 notify_round 同构——写侧唯一入口自己发事件，gateway 提交/工具调用两条路径天然都带推送，无重复代码
2. **文件接口只认登记行 id**：路径穿越防线在 WorkspaceFs + "路径来自 DB" 双层；接口不收 relative_path 参数
3. **md 是首类预览目标**：需求规格说明书等核心产物是 md（见截图场景）；Content-Type 推断表先覆盖 md/docx/pdf/xlsx/csv，其余 octet-stream（浏览器下载兜底）
4. **payload 带 action**：前端可区分"新产物提示卡"与"覆盖更新"（后者静默刷新列表即可，不打扰）
