# 步骤 05：gateway——POST /baselines/seal 端点

> 文件：`src/gateway/api/baselines.rs`、`src/gateway/mod.rs`
> 依赖：[步骤 01](./01-events-and-job-kind.md)（JobKind::Seal）、[步骤 04](./04-worker-seal-job.md)（执行体）

---

## 目标

web 端 seal 直触发端点：校验 + 入队，HTTP 即刻返回受理（异步执行，审计是 LLM 调用不阻塞 HTTP）。

---

## 模块结构

```
src/gateway/api/baselines.rs [改] +seal_baseline_endpoint
src/gateway/mod.rs           [改] 路由注册
```

---

## 核心定义

```rust
// baselines.rs
/// POST /api/projects/{id}/baselines/seal：web 端基线定稿直触发（ADR-019）
/// 202 = 已入队（结果经 SSE baseline_sealed / seal_blocked / seal_rejected 反馈）；
/// 404 项目不存在；409 无 open 基线（同步可判定的廉价守卫前置，省一次无效 job）
pub async fn seal_baseline_endpoint(
    State(state): State<AppState>,
    Path(project_id): Path<i64>,
) -> Result<(StatusCode, Json<SealAcceptedDto>), (StatusCode, String)> {
    // 伪代码：
    // 1. 项目存在校验（404）
    // 2. active_baseline → None → 409 "当前无 open 基线，无需定稿"
    //    （防重复点击：已 sealed 同样在此拒绝——AlreadySealed → 409）
    // 3. state.queue.enqueue(NewJob { project_id, kind: JobKind::Seal, payload: None })
    // 4. 202 { jobId }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SealAcceptedDto { pub job_id: i64 }

// mod.rs 路由注册（紧邻既有 baselines 路由组）：
//   "/api/projects/{id}/baselines/seal"  → post(api::baselines::seal_baseline_endpoint)
```

---

## 调用关系

```
前端「执行基线定稿」按钮（步骤 07）
      ↓ POST /api/projects/{id}/baselines/seal
gateway：404/409 廉价守卫 → queue.enqueue(JobKind::Seal) → 202 {jobId}
      ↓
worker Seal 分支（步骤 04）→ SSE 结果事件 → 前端提示卡
```

---

## 设计要点

1. **gateway 保持薄边界**：只做存在性/状态廉价校验 + 入队，审计与事务守卫全在 worker 执行体；gateway 不碰 LLM（红线）。
2. **同步前置守卫只做"无需 LLM 即可判定"的两条**（无 open 基线 / 已 sealed），OpenGaps/UnconfirmedItems/产物缺失留给执行体统一收口——避免 gateway 与执行体维护两份守卫清单。
3. **幂等性**：重复点击第二次 409（open 基线在执行中被 seal 后）；执行中重复入队的窗口极小且 seal 事务自身幂等拒绝（AlreadySealed），不另做去重。
