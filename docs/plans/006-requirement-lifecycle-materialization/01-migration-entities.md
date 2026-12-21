# 步骤 01：迁移、实体与 DTO 扩展

> 文件：`src/migration/m20251204_000003_requirement_lifecycle.rs`、`src/shared/models/requirement.rs`、`src/shared/models/requirement_source.rs`、`src/shared/schema/api.rs`
> 依赖：无（起点）

---

## 目标

数据库结构三态化落地：requirements 加 `baseline_id` / `origin_id` 两列，状态枚举收缩为三值，溯源 kind 扩展 questionnaire；同步实体与出参 DTO。

---

## 模块结构

```
src/migration/
└── m20251204_000003_requirement_lifecycle.rs   ← 新迁移（命名沿用 mYYYYMMDD_NNNNNN_主题 模式）
src/shared/models/
├── requirement.rs          ← 枚举收缩 + Model 加列
└── requirement_source.rs   ← SourceKind 加 Questionnaire
src/shared/schema/api.rs    ← RequirementOut 加字段 + 动作入参 DTO
src/migration/mod.rs        ← 登记新迁移
```

---

## 核心定义

```rust
// ── migration（sea-orm migration，写法对齐 m20251204_000001_baseline_system.rs）──
// up：
//   1. requirements 加列：
//      baseline_id BIGINT NOT NULL DEFAULT 0   -- 条目归属基线（物化模型，ADR-011）
//      origin_id    BIGINT NOT NULL DEFAULT 0  -- 跨周期同一性（首行 = 自身 id）
//   2. 存量兜底回填（测试数据，用户将清库；迁移自身仍须可执行）：
//      UPDATE requirements SET origin_id = id WHERE origin_id = 0;
//      UPDATE requirements SET status = 'drafted' WHERE status IN ('raw', 'clarifying');
//      UPDATE requirements r SET baseline_id = (
//          SELECT b.id FROM baselines b WHERE b.project_id = r.project_id
//          ORDER BY b.version_no DESC LIMIT 1)
//      WHERE r.baseline_id = 0;
//   3. 约束不删不加（status 为 TEXT 列，枚举值收缩无需改列类型）
// down：删两列（status 值不回填——raw/clarifying 语义已废弃）

// ── models/requirement.rs ──
pub enum RequirementStatus {
    #[sea_orm(string_value = "drafted")]
    Drafted,
    #[sea_orm(string_value = "confirmed")]
    Confirmed,
    #[sea_orm(string_value = "baselined")]
    Baselined,
}   // Raw / Clarifying 变体物理删除（coding-rule §7：不留尸体）

pub struct Model {
    // ...现有字段不变...
    /// 条目归属基线（物化模型：open 基线内的行才可写，ADR-011）
    pub baseline_id: i64,
    /// 跨周期同一性：首行 = 自身 id，副本继承 origin 的 origin_id
    pub origin_id: i64,
}

// ── models/requirement_source.rs ──
pub enum SourceKind {
    Message,
    Attachment,
    ParserOutput,
    /// 问卷答案（ref_id = 轮次 id，quote = 答案文本；ADR-004 修订）
    #[sea_orm(string_value = "questionnaire")]
    Questionnaire,
}

// ── schema/api.rs ──
pub struct RequirementOut {
    // ...现有字段不变...
    pub baseline_id: i64,
    pub origin_id: i64,
}

/// 用户侧条目动作入参（confirm/rollback/retire 共用）
pub struct RequirementActionIn {
    /// 废弃必填（人话理由，落 baseline_items.rationale）；confirm/rollback 可空
    pub rationale: Option<String>,
}
```

---

## 调用关系

```
migration/mod.rs ──登记──► m20251204_000003
shared::models::requirement ◄──── shared::state / requirement_domain / baseline_domain（后续步骤）
shared::schema::api ◄──────────── gateway::api::requirements（步骤 06）
```

---

## 设计要点

1. **status 列不改类型**：TEXT 列 + 枚举收缩只动 Rust 侧变体，存量 `raw/clarifying` 值在迁移内兜底刷成 drafted——真正的数据清理交给用户清库（讨论稿 D10），迁移只保证可执行。
2. **origin_id 用 DEFAULT 0 + 回填 id**：避免 NOT NULL 无默认导致加列失败；0 值在应用层不可能出现（Add 时必写自身 id），仅作为迁移中间态。
3. **baseline_id 回填取项目最新基线**：历史条目无法精确归属历史周期（无记录），测试数据不值得精确回填，近似即可。
4. **DTO 不暴露 created/updated 之外的新时间戳**：物化语义下前端需要 baselineId 判断"此行属于哪个周期"，originId 供将来跨周期演进视图，其余信息走基线详情接口。
