# 步骤 01：题卡状态表迁移 + 实体 + 旧卡回填

> 文件：`src/migration/m20261211_000019_interview_cards.rs`、`src/migration/mod.rs`、`src/shared/models/interview_question_card.rs`、`src/shared/models/mod.rs`
> 依赖：无

---

## 目标

建 `interview_question_cards` 状态表，并把既有题卡（chat_messages 中 role=tool 的 question_card JSON）一次性回填入表。

---

## 核心定义

表结构（迁移，Alias::new 书写）：

```text
interview_question_cards
├── id             bigint PK（雪花）
├── project_id     bigint not null
├── message_id     bigint null        -- 发出卡的 tool_result 消息 id（落库点回填，崩溃孤儿允许 null）
├── batch          int null           -- 发出 run 的批次（溯源）
├── status         string not null    -- ask | listen | wrap_up | answered
├── main           text not null      -- listen 态为空串
├── follow_ups     json not null      -- 字符串数组
├── answer_summary text null          -- 闭合答案摘要（interview_answer 写入，answered 态必有）
├── created_at     bigint not null
└── answered_at    bigint null
索引：idx_iqc_project_msg (project_id, message_id)          -- GET 历史 after 游标
```

实体（`src/shared/models/interview_question_card.rs`，同 questionnaire_item.rs 风格）：

```rust
#[derive(Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, ...)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
pub enum CardStatus {
    #[sea_orm(string_value = "ask")] Ask,
    #[sea_orm(string_value = "listen")] Listen,
    #[sea_orm(string_value = "wrap_up")] WrapUp,
    #[sea_orm(string_value = "answered")] Answered,   // 终态，仅 interview_answer 可达
}

#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "interview_question_cards")]
pub struct Model {
    #[sea_orm(primary_key)] pub id: i64,
    pub project_id: i64,
    pub message_id: Option<i64>,
    pub batch: Option<i32>,
    pub status: CardStatus,
    pub main: String,
    pub follow_ups: Json,
    pub answer_summary: Option<String>,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}
```

回填（迁移 up 内，同 crate 可用 `crate::shared::interview_domain::parse_question_card`）：

```rust
// SELECT id, project_id, batch, content, created_at FROM chat_messages WHERE role='tool'
// 逐行 parse_question_card(content) 命中 → insert row：
//   id = next_id(), project_id, message_id = msg.id, batch = msg.batch,
//   status = card.status（ask/listen/wrap_up 原样）, main, follow_ups,
//   created_at = card.created_at
```

---

## 调用关系

```
Migrator::up（bin 启动自动执行）
  └── m20261211_000019::up
        ├── create_table interview_question_cards
        └── backfill: chat_messages --parse_question_card--> insert 卡行
```

---

## 设计要点

1. **回填保证历史不丢**：既有访谈项目（如「社区」）的题卡只存在于消息 JSON，不回填则 GET 历史断档；回填幂等风险低（迁移只跑一次）。
2. **message_id 可空**：工具层出卡时消息尚未落库（拿不到 id），message_id 由 LoopEngine 落库点回填（步骤 03）；崩溃孤儿行 message_id=null 仍进队列（SSE 回放），历史分页跳过 null。
3. **status 四态**：ask/listen/wrap_up 是发出态，answered 是唯一可达终态——与 questionnaire_items 的 unanswered/answered 同构；闭合不新增表行，原地 UPDATE。
