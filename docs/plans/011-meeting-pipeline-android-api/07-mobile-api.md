# 步骤 7：移动端点组——token 中间件 + 片段上行 + 移动提交路由 + 问卷专用 SSE

> 文件：`src/gateway/auth.rs`（新） · `src/gateway/api/meeting.rs`（新） · `src/gateway/api/mod.rs` · `src/gateway/sse.rs` · `src/gateway/mod.rs` · `src/gateway/api/questionnaire.rs`（assemble_round 可见性调整）
> 依赖：[步骤 1](./01-foundation.md)（token 配置/实体/DTO）· [步骤 2](./02-questionnaire-domain.md)（submit handler 已条目级化）

---

## 目标

安卓端三个能力落地为一个 `/api/mobile` 路由组（静态 token 强制，仅新端点）：片段上行、问卷专用 SSE（只收问卷、payload 携带完整题目结构）、条目级答卷提交（复用现有 handler）。

---

## 模块结构

```
gateway/auth.rs            ← require_api_token 中间件
gateway/api/meeting.rs     ← POST 片段上行
gateway/sse.rs             ← LISTEN 循环抽公共助手 + questionnaire_stream（新端点）
gateway/mod.rs             ← /api/mobile 路由装配（route_layer token 校验）
gateway/api/questionnaire.rs ← assemble_round 改 pub(crate)（mobile SSE 复用整轮 DTO 组装）
```

---

## 核心定义

```rust
// ── gateway/auth.rs（新）──

/// 静态 token 中间件（仅 /api/mobile 路由组挂载）。
/// 校验 Authorization: Bearer <token>，与 cfg.gateway_api_token 常量时间比较；
/// cfg.gateway_api_token == None → 503 "移动端点未启用（未配置 api-token）"；
/// 缺失/不匹配 → 401。token 不落日志（coding-rule §3 敏感信息红线）。
pub async fn require_api_token(
    State(state): State<AppState>, req: Request, next: Next,
) -> Response { /* ... */ }
```

```rust
// ── gateway/api/meeting.rs（新）──

/// POST /api/mobile/projects/{id}/meeting/transcript
pub async fn ingest_transcript(
    State(state): State<AppState>, Path(project_id): Path<i64>,
    Json(input): Json<MeetingTranscriptIn>,
) -> Result<(StatusCode, Json<MeetingTranscriptAck>), (StatusCode, String)> {
    // 1. content 非空；长度 ≤ MAX_FRAGMENT_CHARS（常量，如 20000 字符，防单请求撑爆 NOTIFY/上下文）
    // 2. ensure_project
    // 3. seq = 该项目 max(seq) + 1（无片段则 1）
    // 4. meeting_fragments 插入（content，summary=None）
    // 5. queue.enqueue(Summarize, payload { fragmentId })
    // 6. 202 MeetingTranscriptAck { fragmentId, jobId, seq }
}
```

```rust
// ── gateway/sse.rs：LISTEN 循环抽公共助手 ──

/// 通用 fde_events 监听后台任务（从 stream() 内联代码抽出，stream 与 questionnaire_stream 共用）：
/// 连接失败退避重连、recv 失败重连、按 project_id 过滤、按 kinds 白名单过滤、
/// 客户端断开退出归还连接、重连后调用 on_reconnect（各自补发逻辑）。
/// 事件原文经 on_event(kind, payload) 回调交由调用方加工后发送。
fn spawn_fde_listener(
    pool: sqlx::PgPool, project_id: i64, tx: mpsc::Sender<Result<Event, Infallible>>,
    kinds: &'static [&'static str],
    on_reconnect: impl Fn() -> futures::future::BoxFuture<'static, Vec<Result<Event, Infallible>>>,
) { /* 原 stream() 的循环体搬入，行为不变 */ }

/// GET /api/mobile/projects/{id}/stream/questionnaires
/// 回放段：该项目全部 collecting 轮 → assemble_round 组装整轮 DTO →
///   event "questionnaire_updated"，data = RoundOut JSON（含 items 全量题目结构）
/// 实时段：kinds = [EV_QUESTIONNAIRE_UPDATED]；
///   收到事件后按 payload.roundId 重查轮次 → assemble_round → 发整轮 DTO
///   （轮次已不存在/已收口且查询不到 collecting？——按当前状态原样发，安卓端以 status 判断）
pub async fn questionnaire_stream(...) -> Sse<...> { /* ... */ }
```

```rust
// ── gateway/mod.rs：路由装配 ──

// 移动端点组（token 强制）：
let mobile = Router::new()
    .route("/projects/{id}/meeting/transcript", post(api::meeting::ingest_transcript))
    .route("/projects/{id}/stream/questionnaires", get(sse::questionnaire_stream))
    .route("/projects/{id}/questionnaires/{round_id}/submit", post(api::questionnaire::submit_answers))
    .route_layer(middleware::from_fn_with_state(state.clone(), auth::require_api_token));
Router::new() /* 现有路由不动 */ .nest("/api/mobile", mobile).with_state(state)
```

移动提交路由直接复用 `api::questionnaire::submit_answers`——handler 签名（State + Path + Json）与路径参数完全兼容，零包装。

---

## 调用关系

```
安卓 App
  ├► POST /api/mobile/.../meeting/transcript ─► meeting_fragments 落库 ─► enqueue(Summarize)
  ├► GET  /api/mobile/.../stream/questionnaires ─► 回放 collecting 轮整轮 DTO
  │        └► pg_notify(fde_events) ─► spawn_fde_listener(kinds=[questionnaire_updated])
  │              └► 重查轮次 assemble_round ─► 整轮 DTO 推送（题目结构在内，无 delta/thinking）
  └► POST /api/mobile/.../questionnaires/{rid}/submit ─► submit_answers（与前端同收口点）
```

---

## 设计要点

1. **SSE payload 富化走"gateway 重查"而非 NOTIFY 加大**：现有 `questionnaire_updated` NOTIFY payload 保持 `{roundId, status, progress}` 不变——① 前端零影响；② 完全绕开 8000B 信封上限（题目全量结构可能超限）；③ 数据真源仍是 DB，SSE 推的是读侧快照。
2. **LISTEN 循环抽助手**：重连退避 / 断开归还 / 过滤逻辑两处一致，抽 `spawn_fde_listener` 是 coding-rule §7（大段可复用逻辑抽函数）的直接要求；stream() 行为必须原样不变（重构不换语义，前端 SSE 回归靠既有 sse_stream 测试）。
3. **token 只挂 /api/mobile**：现有前端 API 本期不动（ADR-017 决策 1）；submit 走双路径单 handler，保持"答卷提交单一收口点"（校验/映射/联动逻辑只有一份）。
4. **token 缺省拒绝**：未配置 api-token 时移动组全部 503——与步骤 01 的"忘配即禁用"决策呼应。
5. **片段长度上限常量化**：单片段过长直接 400（调用方该拆段），不做静默截断——溯源原文必须完整。
