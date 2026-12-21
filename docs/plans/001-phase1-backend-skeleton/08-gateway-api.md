# 步骤 08：gateway 最小 API 与 SSE

> 文件：`src/gateway/`（api/ + sse.rs）
> 依赖：[步骤 02](./02-models-migrations.md)、[04](./04-queue-trait.md)

---

## 目标

最小可用 API：项目创建（含附件上传）、对话消息、需求看板/文档中心读取接口、SSE 实时流；用户动作经 queue trait 入队。

---

## 模块结构

```
src/gateway/
├── mod.rs           路由装配 + AppState{db, queue, cfg}
├── api/
│   ├── mod.rs
│   ├── projects.rs  POST /api/projects（multipart：名称/描述/附件）· GET /api/projects · GET /api/projects/{id}
│   ├── chat.rs      POST /api/projects/{id}/chat（发消息 → 落库 + 入队 Start/Resume）· GET 消息历史
│   ├── requirements.rs  GET 需求条目列表（看板）/ 详情（含 sources/clarifications）；确认走 chat 对话，不经本路由写状态
│   └── baselines.rs GET 快照列表 / 详情（diff 已存表）
└── sse.rs           GET /api/projects/{id}/stream：历史回放 + LISTEN fde_events 实时推送
```

---

## 核心定义

```rust
pub struct AppState {
    pub db: DatabaseConnection,
    pub queue: Arc<dyn JobQueue>,       // 入队只经 trait（domain-extra-rule §1）
    pub cfg: Arc<AppConfig>,
}

// chat.rs —— 用户发消息：消息立即落库（恢复历史必须已含），再入队
pub async fn post_chat(State(state): State<AppState>, Path(project_id), Json(ChatIn))
    -> Result<Json<ChatAck>>
{ /* 落 chat_messages → 判断 run 是否 waiting（waiting 则 Resume 否则 Start）→ queue.enqueue → 202 */ }

// sse.rs —— 事件流：先回放历史（消息表 + 未完成 run 状态），再 LISTEN 实时
// 实现注：sea-orm 不暴露 LISTEN，经底层 sqlx PgListener（sqlx-postgres 特性）订阅 fde_events
pub async fn stream(State(state): State<AppState>, Path(project_id)) -> Sse<impl Stream<Item = Event>> {
    /* pg LISTEN fde_events → 过滤 project_id → 翻译为 SSE event
       断线重连：Last-Event-ID 后从消息表补拉 */
}

// DTO（shared/schema，camelCase）：ProjectOut / ChatIn / ChatOut / RequirementOut(含 sources, clarifications) / BaselineOut
```

---

## 调用关系

```
前端 ─► gateway::api ─► shared(models/schema 读写) + queue.enqueue
                            │
前端 ◄─ gateway::sse ◄── pg LISTEN fde_events ◄── worker NOTIFY（步骤07）
                            │
                            └── 历史回放：消息表 + agent_runs 当前状态
```

---

## 设计要点

1. **用户消息先落库再入队**：与 fac-ai-rs ADR-048 语义一致——恢复历史必须已含该消息，避免 stopped/failed 路径丢消息
2. **确认动作走对话不走 REST 写状态**：需求状态机流转只经 shared::state（domain-extra-rule §4），gateway 的 requirements 路由只读；状态由 Agent 在对话中驱动确认
3. **SSE 双通道合一**：历史回放（消息表）+ 实时（NOTIFY）输出同构事件，Last-Event-ID 保证断线补拉不重复
4. **附件上传即入队解析**：multipart 落 WorkspaceFs（uploads/），消息里带解析意图，Agent 用 parse_document 工具按需解析

---

## 测试清单（src/test/gateway/）

- `projects_api.rs`：创建（含附件落 workspace）/ 列表 / 详情
- `chat_api.rs`：发消息落库 + 入队断言（mock queue）/ waiting 态判定为 Resume
- `sse_stream.rs`：历史回放完整 / NOTIFY 事件实时送达 / Last-Event-ID 补拉
