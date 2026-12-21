# 步骤 05：GET 问卷接口 + SSE 白名单

> 文件：`src/gateway/api/questionnaire.rs`（新增）、`src/gateway/api/mod.rs` / `src/gateway/mod.rs`（修改）、`src/gateway/sse.rs`（修改）
> 依赖：[步骤 02](./02-shared-events-sink.md)、[步骤 03](./03-shared-dto.md)

---

## 目标

问卷查询接口（列表/详情）上线，SSE 白名单加入 `questionnaire_updated`，前端问卷页签具备数据源。

---

## 模块结构

```
src/gateway/api/
├── questionnaire.rs  [新增] GET ×2（submit 在步骤 06 加入本文件）
└── mod.rs            [修改] pub mod questionnaire;
src/gateway/mod.rs    [修改] 两条 GET 路由
src/gateway/sse.rs    [修改] 白名单加 EV_QUESTIONNAIRE_UPDATED（常量来自 shared::events）
```

---

## 核心定义

```rust
// src/gateway/api/questionnaire.rs
//! 问卷读侧（列表/详情）；写侧 submit 见步骤 06。

/// GET /api/projects/{id}/questionnaires
/// 轮次列表（created_at 降序）+ 各轮 items（sort_order 升序）+ progress 计算
/// 兜底告警：发现最新 run 为 waiting 但无任何 collecting 轮（出卷窗口异常残留）时
///   tracing::warn! 结构化告警（run_id/batch），提示人工排查——正常路径已被步骤 04
///   "先出卷后 complete"时序保证自愈，此处仅作观测兜底
pub async fn list_questionnaires(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<Json<Vec<QuestionnaireRoundOut>>, (StatusCode, String)>

/// GET /api/projects/{id}/questionnaires/{round_id}
pub async fn get_questionnaire(
    State(state): State<AppState>,
    Path((project_id, round_id)): Path<(i64, i64)>,
) -> Result<Json<QuestionnaireRoundOut>, (StatusCode, String)>
// 404：项目或轮次不存在；轮次不属于该项目 → 404
```

路由（gateway/mod.rs）：

```rust
.route("/api/projects/{id}/questionnaires",
    get(api::questionnaire::list_questionnaires))
.route("/api/projects/{id}/questionnaires/{round_id}",
    get(api::questionnaire::get_questionnaire))
```

sse.rs 白名单（matches! 处追加，常量已由步骤 02 改从 shared::events 引入）：

```rust
if !matches!(kind,
    EV_RUN_STARTED | EV_AGENT_DELTA | EV_AGENT_SUSPENDED | EV_RUN_FINISHED | EV_RUN_FAILED
    | EV_QUESTIONNAIRE_UPDATED,
) { continue; }
```

---

## 调用关系

```
前端页签加载 ─▶ GET /questionnaires ─▶ shared/models 查询 ─▶ DTO 组装（含 progress）
SSE 通道    ─▶ LISTEN fde_events ─▶ questionnaire_updated ─白名单─▶ 前端增量刷新
```

---

## 设计要点

1. **全量拉取 + 事件增量**：问卷无 Last-Event-ID 回放语义，断线重连后前端重拉列表兜底（与 run_status 重连自愈思路一致）。
2. **进度口径**：answered = status ∈ {answered, skipped}（Q4：跳过视为完成，否则永远无法答满提交）。
3. **白名单消费同一常量**：生产方（worker/gateway）与消费方（sse.rs）共用 `EV_QUESTIONNAIRE_UPDATED`，未知事件仍丢弃（契约事件名收敛）。
4. **只读接口无状态机校验**：读侧不校验轮次状态合法性，写侧（worker 出卷 / gateway submit）才是状态机入口。
