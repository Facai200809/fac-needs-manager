# 步骤 6：基线 API 扩展 + 基线 #1 挂接项目创建

> 文件：`src/gateway/api/{baselines,projects}.rs`、`src/gateway/mod.rs`
> 依赖：[步骤 2](./02-baseline-domain.md)

---

## 目标

gateway 对外暴露基线体系只读面；项目创建同事务挂接基线 #1（ADR-011：资产自诞生有归属）。

---

## 模块结构

```
src/gateway/api/baselines.rs    [改] 列表扩展 + active 端点
src/gateway/api/projects.rs     [改] create_project 挂接
src/gateway/mod.rs              [改] 路由注册
```

---

## 核心定义

```rust
// ── baselines.rs ─────────────────────────────────────────────────────
// GET /api/projects/{id}/baselines           → Vec<BaselineOut>（status/items/pendingCount，versionNo 降序）
// GET /api/projects/{id}/baselines/active    → BaselineOut | 204（活跃基线；前端工作面板"当前周期"卡）
// GET /api/projects/{id}/baselines/{bid}     → BaselineOut（详情含 items）
// 全部只读，走 baseline_domain::list_with_progress / active_baseline

// ── projects.rs（create_project 内）──────────────────────────────────
// 项目 insert 与基线 #1 同事务（tx.begin）：
//   let tx = state.db.begin().await?;
//   project.insert(&tx) → 附件落 WorkspaceFs（既有逻辑）
//   baseline_domain::ensure_initial_baseline(&tx, project_id)   // 幂等，version_no = 1, status = open
//   tx.commit()

// ── gateway/mod.rs ──────────────────────────────────────────────────
// .route("/api/projects/{id}/baselines/active", get(api::baselines::get_active_baseline))
```

---

## 调用关系

```
POST /api/projects ──► [tx] project insert → WorkspaceFs.prepare → ensure_initial_baseline ──► commit
GET  /api/projects/{id}/baselines          ──► list_with_progress
GET  /api/projects/{id}/baselines/active   ──► active_baseline
GET  /api/projects/{id}/baselines/{bid}    ──► BaselineOut（详情）
```

---

## 设计要点

1. **基线 #1 与项目同事务**：项目存在而基线缺失的中间态会破坏"资产必有归属"不变量；ensure_initial_baseline 幂等设计让事务重试安全
2. **active 端点单独出**：前端工作面板与 Agent（baseline_query）都高频取活跃基线，独立端点避免前端在列表里过滤
3. **读侧全部经领域服务**：baselines.rs 从"直查实体"改为走 baseline_domain，保证进度口径（pendingCount 现算规则）单点维护
4. **旧 DTO 消费方兼容**：BaselineOut 新增字段为增量，既有前端消费（如未来基线页）不破坏；`/baselines/{bid}` 语义不变
