# 步骤 1：问卷题目表加 display 三列

> 文件：`src/migration/m20251209_000001_questionnaire_display_columns.rs`、`src/shared/models/questionnaire_item.rs`、`src/migration/mod.rs`
> 依赖：无

---

## 目标

questionnaire_items 表增加人话版题面/选项/答案三列（可空），旧轮次三列为 NULL，读取侧按 fallback 处理。

---

## 模块结构

```
src/migration/
├── mod.rs                                              ← 登记新迁移
└── m20251209_000001_questionnaire_display_columns.rs   ← ALTER TABLE 三列
src/shared/models/questionnaire_item.rs                 ← Model 加对应字段
```

---

## 核心定义

```rust
// m20251209_000001_questionnaire_display_columns.rs（仿 audit_gap_tables 迁移风格，
// 列名用 Alias::new 书写便于 selfcheck 契约登记）
//   ALTER TABLE questionnaire_items ADD COLUMN
//     display_question  text      NULL   -- 人话版题面（翻译者产物；NULL=未翻译/回退）
//     display_options   json      NULL   -- 人话版选项（下标与前 N 项原版 options 一一对应，
//                                        //   末尾可多一项「你帮我定」逃生选项）
//     display_answer    text      NULL   -- 用户实际看到/点选的答案文本（回显用）

// questionnaire_item.rs Model 追加：
pub display_question: Option<String>,
pub display_options: Option<Json>,
pub display_answer: Option<String>,
```

---

## 调用关系

```
Migrator::up → 新迁移 ALTER TABLE（已有库自动升级）
worker 出卷写侧 / gateway 提交写侧 → ItemActive 新字段（步骤 3/4 消费）
```

---

## 设计要点

1. 三列全部可空：翻译是增强层，回退原版时 display_* 保持 NULL，前端 fallback 原版——正确性不依赖翻译成功
2. display_options 与原版 options 前缀下标对齐是「提交侧零 LLM 直映射」的结构前提（步骤 4 消费），列注释写明该契约
3. display_answer 存用户实际提交文本而非翻译回写：用户回看必须认得自己答过的内容（ADR-016 决策 4）
4. 不动 questionnaire_rounds 表：round 层无双版本需求
