# 步骤 05：题卡交付——mobile 专用 SSE 与历史 GET

> 文件：`src/shared/events.rs`（改）、`src/gateway/sse.rs`（改）、`src/gateway/api/interview.rs`（改）、`src/shared/schema/api.rs`（改）
> 依赖：[步骤 03](./03-interview-question-tool.md)（题卡消息与 NOTIFY）、[步骤 04](./04-interview-ingest-recording.md)（端点骨架）

---

## 目标

题卡双通道：`GET /stream/questions`（回放当前卡 + NOTIFY 实时推，镜像问卷 SSE 骨架）与 `GET /interview/questions`（历史倒序分页，含已答卡）；需求溯源 DTO 附片段时间戳。

---

## 模块结构

```
src/shared/events.rs          [改] +EV_QUESTION_CARD（"question_card_updated"）
src/shared/schema/api.rs      [改] QuestionCardDTO · RequirementSourceDto 扩展
src/gateway/sse.rs            [改] +question_card_stream（镜像 questionnaire_stream）
src/gateway/api/interview.rs  [改] +list_question_cards
src/gateway/mod.rs            [改] mobile 组挂载 2 条路由
```

---

## 核心定义

```rust
// shared/schema/api.rs
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionCardDto {
    pub message_id: i64,
    pub status: String,           // "ask" | "listen" | "wrap_up"
    pub main: String,
    pub follow_ups: Vec<String>,
    pub created_at: i64,
}

// 需求溯源 DTO：fragment kind 附时间戳（web 详情抽屉/PAD 复核跳录音用）
pub struct RequirementSourceDto {
    pub kind: String,
    pub ref_id: i64,
    pub quote: Option<String>,
    /// kind=fragment 时填充（查片段行）：录音跳转定位三要素
    pub fragment: Option<FragmentRefDto>,   // { seq, startSec, endSec }
}

// gateway/sse.rs：question_card_stream —— 逐段镜像 questionnaire_stream 骨架
pub async fn question_card_stream(State, Path(project_id)) -> Result<Sse<…>, …> {
    // 回放段：查该项目 role=tool 消息倒序，interview_domain::parse_question_card
    // 命中的第一条（= 当前卡）组装 DTO 发出；无题卡则回放段为空
    // 实时段：spawn_fde_listener(pool, project_id, tx, &[EV_QUESTION_CARD], …)
    //   收到 NOTIFY → 按 payload.messageId 查消息 → parse → 整卡 DTO（查不到丢弃）
    // 重连回调：重发当前卡快照（同回放段逻辑）
}

// gateway/api/interview.rs：GET /api/mobile/projects/{id}/interview/questions?after=&limit=
pub async fn list_question_cards(...) -> ... {
    // role=tool 消息倒序，after=message_id 游标，limit 缺省 20 上限 100
    // 逐条 parse_question_card 过滤 → Vec<QuestionCardDto>（含已答卡，时间序即状态）
}
```

---

## 调用关系

```
worker 出题 ──notify_event(EV_QUESTION_CARD, {messageId})──► PG NOTIFY
PAD ──GET /stream/questions──► question_card_stream
  ├─ 回放段：查最新题卡消息 → parse → QuestionCardDto
  └─ 实时段：NOTIFY → 查消息 → parse → QuestionCardDto

PAD ──GET /interview/questions?after=N──► list_question_cards ──► 倒序分页 DTO
Web 需求详情 ──GET /api/projects/{id}/requirements──► sources[].fragment{seq,start,end}
  └─ 组装处批量查片段行（避免 N+1：单条目 sources ≤ 数条，逐条查可接受）
```

---

## 设计要点

1. **SSE 与 GET 职责分离**（ADR-018 决策 5）：回放段只恢复当前卡（提词卡只关心最新一张），历史追溯走 GET 请求-响应模型——SSE 全量回放是纯冗余
2. **富化走 gateway 重查**：NOTIFY payload 只带 `{messageId}`，对齐问卷通道"SSE 推读侧快照、DB 是真源、绕开 8000B 信封上限"的既定决策
3. **断连窗口补齐路径**：重连先收回放段当前卡，PAD 再按 `after=<上次已见 messageId>` 拉 GET 增量——中间卡不漏
4. **"已答"不是状态**：题卡不可变，新卡出现即旧卡作废；GET 返回全部卡，前端按时间序判断，零状态机
5. **题卡查询解析在应用层做**（`parse_question_card` 遍历 role=tool 消息）：一场访谈几十条 tool 消息，全量解析成本可忽略，不值得为它建索引或冗余表
