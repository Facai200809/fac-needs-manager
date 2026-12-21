# 步骤 1：迁移与实体改造

> 文件：`src/migration/m20251204_000001_baseline_system.rs`、`src/shared/models/{baseline,requirement,baseline_item,questionnaire_round}.rs`、`src/shared/schema/api.rs`
> 依赖：无

---

## 目标

一次迁移落全部表结构变更；实体与 DTO 同步，为领域服务提供类型基础。

---

## 模块结构

```
src/migration/m20251204_000001_baseline_system.rs   [新]
src/shared/models/baseline.rs                       [改]
src/shared/models/requirement.rs                    [改]
src/shared/models/baseline_item.rs                  [新]
src/shared/models/questionnaire_round.rs            [改]
src/shared/schema/api.rs                            [改]
src/migration/mod.rs                                [改] 注册迁移
```

---

## 核心定义

```rust
// ── 迁移（幂等，create/alter if not exists 风格与既有迁移一致）────────────
// 1. baselines：DELETE FROM baselines（存量仅测试数据，README 设计语义 1）
//    ALTER TABLE baselines ADD COLUMN IF NOT EXISTS status TEXT NOT NULL DEFAULT 'open'
// 2. baseline_items（变更登记，ADR-011）：
//    id BIGINT PK / project_id BIGINT / baseline_id BIGINT / requirement_id BIGINT
//    operation TEXT（add|modify|retire）/ rationale TEXT NOT NULL
//    before_version INT NULL（modify/retire 时记录条目变更前版本）
//    created_at BIGINT；INDEX (baseline_id)
// 3. requirements：ADD COLUMN IF NOT EXISTS deleted_at BIGINT NULL（retire 软删）
// 4. questionnaire_rounds：ADD COLUMN IF NOT EXISTS purpose TEXT NOT NULL DEFAULT 'ask'

// ── baseline.rs ────────────────────────────────────────────────────────
#[derive(Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, Serialize, Deserialize)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum BaselineStatus { Open, Sealed }   // as_str() 与 RequirementStatus 同构

// Model 增加：pub status: BaselineStatus

// ── baseline_item.rs（新实体，仿 requirement_source.rs 布局）────────────
#[derive(Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, ...)]
pub enum ChangeOp { Add, Modify, Retire }  // string_value: add / modify / retire

pub struct Model { id, project_id, baseline_id, requirement_id,
                   pub operation: ChangeOp, pub rationale: String,
                   pub before_version: Option<i32>, pub created_at: i64 }

// ── requirement.rs ─────────────────────────────────────────────────────
// Model 增加：pub deleted_at: Option<i64>

// ── questionnaire_round.rs ─────────────────────────────────────────────
pub enum RoundPurpose { Ask, BaselineSeal }  // string_value: ask / baseline_seal
// Model 增加：pub purpose: RoundPurpose

// ── schema/api.rs（DTO，camelCase）────────────────────────────────────
pub struct BaselineItemOut { id, requirementId, operation: String,
                             rationale, beforeVersion: Option<i32>, createdAt: i64 }
// BaselineOut 扩展：pub status: String,
//                   pub items: Vec<BaselineItemOut>,      // 详情/进度用
//                   pub pendingCount: i64,                // 未 confirmed 条目数（进度）
```

---

## 调用关系

本步骤纯类型层，无调用链。`migration/mod.rs` 的 `Migrator::migrations()` 追加新迁移。

---

## 设计要点

1. **存量清空而非回填**：baselines 现有行仅来自单元测试，无真实资产；回填 sealed 会引入"来历不明"的快照，污染首次定稿前的对账
2. **purpose 放问卷轮次而非消息表**：轮次是出卷的天然载体，submit 时按轮次识别定稿卷，无需解析消息内容（黑盒不可靠）
3. **retire 走 deleted_at 而非新状态值**：状态机保持 ADR-004 语义纯净；软删语义与 projects 表既有模式同构
4. **BaselineOut 带进度字段**：前端基线详情页需要"哪些条目还没确认"，现算不落列（与问卷进度口径一致，避免双真源）
