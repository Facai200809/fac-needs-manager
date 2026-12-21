# 步骤 01：问卷双表实体 + 建表迁移

> 文件：`src/shared/models/questionnaire_round.rs`、`src/shared/models/questionnaire_item.rs`、`src/migration/m20251203_000001_create_questionnaire_tables.rs`
> 依赖：无

---

## 目标

新增问卷轮次与问题条目两张 sea-orm 实体表及幂等迁移，作为问答独立存库的持久化底座。

---

## 模块结构

```
src/shared/models/
├── questionnaire_round.rs   [新增]
├── questionnaire_item.rs    [新增]
└── mod.rs                   [修改] pub mod questionnaire_round; pub mod questionnaire_item;
src/migration/
├── m20251203_000001_create_questionnaire_tables.rs [新增]
└── mod.rs                   [修改] 登记迁移
```

---

## 核心定义

```rust
// questionnaire_round.rs —— 一次 ask_user 挂起 = 一轮问卷（可含多个挂起调用/多题）

/// 轮次状态（TEXT 列 snake_case）
pub enum RoundStatus {
    Collecting,   // 收集中
    Submitted,    // 已提交（答案已写入 + Resume 已入队）
    Superseded,   // 同 run 被新一轮问卷取代
    Invalidated,  // run 收口（completed/failed/budget_exhausted）时仍未提交
}

pub struct Model {
    pub id: i64,                    // PK，next_id()
    pub project_id: i64,            // idx
    pub run_id: i64,                // 产生该轮的 run
    pub batch: i32,                 // 挂起坐标（对齐 run）
    pub turn: Option<i32>,
    pub summary: Option<String>,    // Agent 挂起 summary（"等待你的回答 0/7"）
    pub status: RoundStatus,
    pub tool_use_ids: Json,         // 本轮挂起调用 toolUseId 数组（Resume decisions 生成依据）
    pub created_at: i64,
    pub submitted_at: Option<i64>,
}
```

```rust
// questionnaire_item.rs —— 单道题

pub enum ItemStatus {
    Unanswered,
    Answered,
    Skipped,   // 用户显式跳过（Q4 决议）
}

pub struct Model {
    pub id: i64,                    // PK
    pub round_id: i64,              // idx
    pub project_id: i64,            // idx 冗余，按项目直查溯源
    pub question_key: String,       // Agent 的 question_id，缺省回退下标字符串（现规则）
    pub sort_order: i32,            // 轮内顺序（跨调用按 suspendedCalls 顺序扁平化）
    pub question: String,           // 问题文本（args.questions[].text）
    pub options: Option<Json>,      // 快捷选项字符串数组
    pub multi_select: bool,         // ask_user args 的 multi_select（默认 false）
    pub answer: Option<String>,     // 用户答案（skip 时为空）
    pub answer_text: Option<String>,// 答卷附言（原 content 通道）
    pub status: ItemStatus,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}
```

迁移（对齐 m20251130_000001 风格）：

```rust
// m20251203_000001_create_questionnaire_tables.rs
// create table if not exists questionnaire_rounds (...)  —— 索引：
//   idx_rounds_project(project_id, created_at desc)
//   idx_rounds_run(run_id)
// create table if not exists questionnaire_items (...)   —— 索引：
//   idx_items_round(round_id, sort_order)
//   idx_items_project(project_id, created_at desc)
```

---

## 调用关系

```
migration/mod.rs → Migrator::up → 建两表
worker/步骤04、gateway/步骤05/06 → 经两实体读写（只经 shared）
```

---

## 设计要点

1. **双表而非单表**：轮次承载进度（0/7）、summary、superseded/invalidated 状态与 tool_use_ids（Resume decisions 依据）；单表无处安放轮次语义（ADR-009 备选对比）。
2. **multi_select 落库**：ask_user args 里 multi_select 决定前端多选渲染，不落库则历史回显丢失该语义。
3. **answer_text 单列**：原 `POST /chat` 的 content 文本通道语义保留，不与结构化 answer 混列。
4. **project_id 冗余**：溯源查询（需求详情聚合、按项目导出）免 join。
5. **不动 clarifications 表**：本步骤不删不改，冻结处置在步骤 08。
