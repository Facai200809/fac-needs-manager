# 步骤 1：地基——配置项、Summarize job、迁移与实体 DTO

> 文件：`src/shared/config.rs` · `src/shared/models/agent_run_job.rs` · `src/shared/models/meeting_fragment.rs`（新） · `src/shared/models/questionnaire_item.rs` · `src/shared/models/mod.rs` · `src/shared/events.rs` · `src/shared/schema/api.rs` · `src/worker/questionnaire.rs` · `src/migration/m20251210_000001_meeting_fragments.rs`（新） · `src/migration/mod.rs`
> 依赖：无（地基步骤）

---

## 目标

落齐后续所有步骤依赖的基础设施：静态 token 与纪要模型配置项、`JobKind::Summarize`、会议片段表迁移与实体、`answer_source` 列、问卷轮次 NOTIFY 助手下沉共享层。

---

## 模块结构

```
shared/config.rs          ← 配置加载唯一入口（coding-rule §5）
shared/models/            ← sea-orm 实体归口
shared/schema/api.rs      ← 对外 DTO 归口
shared/events.rs          ← 事件信封唯一出口
migration/                ← 迁移归口
```

---

## 核心定义

```rust
// ── shared/config.rs ──

/// AppConfig 增字段：
pub gateway_api_token: Option<String>,   // [gateway] api-token；None = 移动端点全部拒绝（未启用）

// LlmConfig 增字段：
pub summarizer_model: Option<String>,    // 纪要总结模型名（可选；缺省用默认模型，语义同 translator-model）

// GatewaySection 增：api_token: Option<String>（kebab-case: api-token）
// from_env_fallback：gateway_api_token 取 env GATEWAY_API_TOKEN（可缺省）
```

```rust
// ── shared/models/agent_run_job.rs ──

pub enum JobKind {
    Start,
    Resume,
    #[sea_orm(string_value = "summarize")]
    Summarize,   // 会议纪要总结 job（payload {fragmentId}，ADR-017 决策 2）
}
// as_str 同步补 "summarize"
```

```rust
// ── shared/models/meeting_fragment.rs（新实体，表 meeting_fragments）──

pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,                    // 雪花 ID
    pub project_id: i64,
    pub seq: i32,                   // 项目内片段序号（1 起，ingest 时取 max+1）
    pub content: String,            // ASR 转写原文（溯源一级依据，全量保留）
    pub summary: Option<String>,    // 纪要总结产物（None = 待总结 / 失败回退前）
    pub created_at: i64,
}
```

```rust
// ── shared/models/questionnaire_item.rs ──
// Model 增字段：
pub answer_source: Option<String>,   // "user" | "meeting"；None = 旧数据（迁移默认 NULL）
```

```rust
// ── migration/m20251210_000001_meeting_fragments.rs ──
// 1. CREATE TABLE meeting_fragments（id BIGINT PK, project_id BIGINT NOT NULL,
//    seq INT NOT NULL, content TEXT NOT NULL, summary TEXT NULL, created_at BIGINT NOT NULL）
// 2. ALTER TABLE questionnaire_items ADD COLUMN answer_source VARCHAR NULL
// 3. CREATE INDEX idx_meeting_fragments_project ON meeting_fragments(project_id, seq)
```

```rust
// ── shared/schema/api.rs ──

/// QuestionnaireItemOut 增字段：
pub answer_source: Option<String>,

/// 移动端片段上行入参（ADR-017 决策 1）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MeetingTranscriptIn {
    pub content: String,
}

/// 片段上行应答（202：已落库并入队总结）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MeetingTranscriptAck {
    pub fragment_id: i64,
    pub job_id: i64,
    pub seq: i32,
}

/// SubmitAck 增字段：
pub round_closed: bool,   // 本轮是否已全部条目终态并自动收口（true 才发生了对话联动）
```

```rust
// ── shared/events.rs：问卷轮次 NOTIFY 助手下沉（原 worker/questionnaire.rs 私有 notify_round）──

/// 问卷轮次变更统一出口（gateway / worker / agent 工具共用）
pub fn notify_questionnaire_round(
    db: &DatabaseConnection, project_id: i64, round_id: i64,
    status: &str, answered: i64, total: i64,
) -> anyhow::Result<()> { /* payload { roundId, status, progress: { answered, total } } */ }
```

`worker/questionnaire.rs` 的私有 `notify_round` 改为委托 `events::notify_questionnaire_round`（删除原实现，不留尸体）。

---

## 调用关系

```
gateway(worker/agent) ──► shared::events::notify_questionnaire_round ──► pg_notify('fde_events')
JobKind::Summarize ──► agent_run_jobs.kind = 'summarize'（VARCHAR 列，无需迁移改列）
```

---

## 设计要点

1. **NOTIFY 助手下沉而非复制**：步骤 02（gateway）、06（agent 工具）都要在闭合条目后 NOTIFY，worker 已有同名私有实现——按复用决策树下沉到 shared/events.rs（事件信封本就是该文件职责），worker 改委托。
2. **answer_source 用可空 VARCHAR 而非枚举列**：旧数据无法回填来源，NULL 表达"迁移前数据"语义；值域约束在领域服务层校验（步骤 02），数据库不加 CHECK（迁移成本 > 收益）。
3. **Summarize 走 job 而非 gateway 内联**：LLM 调用是慢 IO，必须进 worker 队列与既有 run 串行体系（步骤 03），gateway 保持薄边界。
4. **token 缺省即禁用**：`gateway_api_token = None` 时移动端点全部拒绝，避免"忘配 token = 裸奔上线"的静默降级。
5. **片段序号 seq 单调**：安卓端与排障都按序号对账；取 max+1 在 ingest 时定，不依赖数据库自增（雪花 ID 主键体系一致性）。
