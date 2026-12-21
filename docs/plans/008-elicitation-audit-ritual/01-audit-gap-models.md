# 步骤 01：审计记录与缺口登记表（实体 + 迁移）

> 文件：`src/shared/models/completeness_audit.rs`、`src/shared/models/gap_item.rs`、`src/migration/m20251208_000001_audit_gap_tables.rs`
> 依赖：无

---

## 目标

落 ADR-015「审计记录落库」与「缺口登记表持久化」的存储层：两张新表 + sea-orm 实体，供审计领域服务（步骤 02）读写。

---

## 模块结构

```
src/shared/models/
├── completeness_audit.rs   [增]
├── gap_item.rs             [增]
└── mod.rs                  [改] pub mod 声明
src/migration/
└── m20251208_000001_audit_gap_tables.rs   [增] + mod.rs 登记
```

---

## 核心定义

```rust
/// 完整性审计记录（ADR-015）：审计者每次独立调用的产物，batch 收口产生
pub struct Model {
    pub id: i64,              // 雪花 PK（base.rs 生成器，53 位布局）
    pub project_id: i64,
    pub baseline_id: Option<i64>, // 无 open 基线时为 None（审计仍可跑，gate 只认挂基线的）
    pub run_id: i64,
    pub batch: i32,
    pub turn: i32,
    /// 七维判定数组：[{ key, status: closed|partial|blank, evidenceIds: [i64], gaps: [{description, suggestion}] }]
    /// 原样存档（审计原文），结构化校验由 audit_domain 在写入前完成
    pub dimensions: Json,
    /// closed 维度数（0~7），冗余存储供列表页直读
    pub closed_count: i32,
    /// 审计者一句话总评
    pub summary: Option<String>,
    /// active = 当前生效；replaced = 被同基线更新的审计覆盖
    pub status: String,
    pub created_at: i64,
}

/// 缺口登记表条目（ADR-015 决策 5）：审计产出的 partial/blank 项，跨轮存活
pub struct Model {
    pub id: i64,
    pub project_id: i64,
    pub baseline_id: Option<i64>,
    pub audit_id: i64,        // 产生该缺口的审计记录
    /// 七维 key（见 audit_domain::AUDIT_DIMENSIONS）
    pub dimension: String,
    pub description: String,  // 缺口描述
    pub suggestion: String,   // 建议提问（带快捷选项的文本）
    /// open = 待处理；asking = 已发出问卷待答；closed = 已闭合
    pub status: String,
    /// 闭合依据：用户答卷原话 / 窗口②驳回备注 / "审计闭合"（后续审计覆盖）
    pub close_note: Option<String>,
    pub created_at: i64,
    pub closed_at: Option<i64>,
}
```

迁移：两表建表 + 索引 `(project_id, created_at)`、`(baseline_id, status)`（gap_items 另加 `(baseline_id, status)` 供 gate 查询）、`(audit_id)`。

---

## 调用关系

```
migration/mod.rs ──登记──► m20251208_000001（建表）
audit_domain（步骤 02）──读写──► completeness_audit / gap_item 实体
```

---

## 设计要点

1. **dimensions 存原文 JSON 而非拆表**：审计记录是"审计原文存档"（定稿卷要附原文，ADR-015 决策 4），结构化消费走 gap_items；拆维表会带来对账复杂度，原文 JSON 足够
2. **status=replaced 而非删除**：审计历史是溯源资产（哪轮审计发现了什么），替换关系保留行；gate/摘要查询只取 active
3. **closed_count 冗余**：列表/事件 payload 高频读，避免每次反序列化 dimensions
4. **gap 独立成表而非塞在 dimensions 里**：缺口要跨轮改状态（open→asking→closed）并带 close_note，必须有行级更新能力
5. 复用 `base.rs` 的雪花生成与 `now_millis()`，遵循既有实体文件结构（Relation/ActiveModel 模式与 questionnaire_round 同构）
