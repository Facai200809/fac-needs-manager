# 步骤 02：领域模型与迁移

> 文件：`src/shared/models/`、`src/shared/schema/`、`src/shared/state.rs`、`src/migration/`
> 依赖：[步骤 01](./01-crate-scaffold.md)

---

## 目标

六张表实体与迁移落库，需求状态机领域服务就位（唯一流转入口）。

---

## 模块结构

```
src/shared/models/
├── mod.rs                实体登记
├── base.rs               now_millis 等公共列工具
├── project.rs            projects
├── requirement.rs        requirements（含 RequirementStatus 枚举）
├── clarification.rs      clarifications
├── requirement_source.rs requirement_sources（追溯链）
├── baseline.rs           baselines
├── chat_message.rs       chat_messages（对话消息，checkpoint/回放载体）
├── agent_run.rs          agent_runs（HITL checkpoint 载体）
└── agent_run_job.rs      agent_run_jobs（队列载体）
src/shared/schema/        DTO（serde camelCase，与实体分离）
src/shared/state.rs       状态机唯一流转入口
src/migration/            sea-orm 迁移 + lib.rs 迁移清单
```

---

## 核心定义

```rust
// project.rs
pub struct Model {
    pub id: i64,                  // 雪花 ID
    pub name: String,
    pub description: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
}

// requirement.rs —— 状态机载体
#[derive(DeriveActiveEnum, Clone, Debug, PartialEq, Eq)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
pub enum RequirementStatus { Raw, Clarifying, Drafted, Confirmed, Baselined }

pub struct Model {
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub story: String,                  // 用户故事（作为/想要/以便）
    pub acceptance_criteria: Json,      // Gherkin 数组
    pub status: RequirementStatus,
    pub version: i32,                   // 快照版本号，确认/基线时递增
    pub created_at: i64,
    pub updated_at: i64,
}

// clarification.rs —— 澄清问答
pub struct Model {
    pub id: i64,
    pub requirement_id: i64,
    pub question: String,
    pub options: Option<Json>,          // 快捷选项（前端按钮）
    pub answer: Option<String>,
    pub status: ClarificationStatus,    // Open | Answered | Skipped
    pub created_at: i64,
    pub answered_at: Option<i64>,
}

// requirement_source.rs —— 追溯链（客户原话留痕）
pub struct Model {
    pub id: i64,
    pub requirement_id: i64,
    pub kind: SourceKind,               // Message | Attachment | ParserOutput
    pub ref_id: i64,                    // 消息 ID / 附件 ID
    pub quote: Option<String>,          // 原话摘录
    pub created_at: i64,
}

// chat_message.rs —— 对话消息（gateway 落库 / checkpoint 恢复历史 / SSE 回放的统一载体）
// role 枚举对齐 fac-ai-rs MessageRole（User/Assistant/System），store.rs 拷贝零改写
#[derive(DeriveActiveEnum)]
pub enum MessageRole { User, Assistant, System }

pub struct Model {
    pub id: i64,
    pub project_id: i64,
    pub role: MessageRole,
    pub content: Json,                  // ContentBlock 数组（对齐 fac-ai-rs 消息结构）
    pub run_id: Option<i64>,            // 关联 agent_runs（Agent 消息归属）
    pub batch: Option<i32>,             // checkpoint 坐标（用户输入 batch 有值，turn = None）
    pub turn: Option<i32>,
    pub created_at: i64,
}

// baseline.rs —— 版本快照（v1 只存快照 + diff）
pub struct Model {
    pub id: i64,
    pub project_id: i64,
    pub version_no: i32,
    pub snapshot: Json,                 // 基线时刻全量需求条目
    pub diff_from: Option<Json>,        // 与上一版 diff
    pub created_at: i64,
}

// agent_run.rs —— checkpoint 载体（字段对齐 fac-ai-rs 快照语义，便于拷贝）
pub struct Model {
    pub id: i64,
    pub project_id: i64,
    pub status: String,                 // running/waiting/completed/failed/stopped/budget_exhausted
    pub batch: i32,
    pub turn: i32,
    pub total_turns: i32,
    pub cost_cny: f64,
    pub state: Option<Json>,            // {"suspended_calls": [...]}
    pub summary: Option<String>,
    pub updated_at: i64,
}

// agent_run_job.rs —— 队列载体（对齐 fac-ai-rs agent_run_jobs）
pub struct Model {
    pub id: i64,
    pub project_id: i64,
    pub kind: JobKind,                  // Start | Resume
    pub payload: Option<Json>,          // Resume 携带用户输入/决策
    pub status: JobStatus,              // Pending | Claimed | Completed | Failed
    pub claimed_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

// src/shared/state.rs —— 唯一流转入口（domain-extra-rule §4）
pub fn transition(req: &RequirementModel, to: RequirementStatus)
    -> Result<RequirementModel, StateError>
{ /* 合法流转表校验 + version 递增规则；非法流转返回 StateError */ }

// 合法流转表：raw→clarifying→drafted→confirmed→baselined
//            clarifying↔drafted（追问回退）、confirmed→drafted（变更触发新版本）
```

---

## 调用关系

```
migration ──建表──► PG
shared::state::transition ◄── agent(结构化/确认) 与 gateway(用户确认) 一律经此流转
models ◄── 全部模块经 shared 读写
```

---

## 设计要点

1. **字段对齐 fac-ai-rs 快照/队列语义**（status/batch/turn/state.suspended_calls/payload），步骤 05 拷贝 store.rs、job.rs 时改造成本最小
2. **transition 是唯一流转入口**：domain-extra-rule §4 的豁免点；流转规则集中一处，gateway/agent 旁路写被静态检测拦截
3. **追溯链独立成表**：需求条目可回溯到客户原话/附件，是方法论追溯性的落地，也是澄清引擎冲突分析的输入

---

## 测试清单（src/test/shared/）

- `state_transition.rs`：合法路径全通过 / 非法跳转（raw→confirmed 等）报错 / confirmed→drafted 版本递增
- `models_crud.rs`：testcontainers PG 下八表基本读写
