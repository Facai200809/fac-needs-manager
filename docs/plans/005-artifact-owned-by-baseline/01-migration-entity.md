# 步骤 1：artifacts 表 + 实体/DTO

> 文件：`src/migration/m20251204_000002_artifacts_table.rs`、`src/shared/models/artifact.rs`、`src/shared/schema/api.rs`、`src/migration/mod.rs`
> 依赖：004 计划全部（baseline status 列已存在）

---

## 目标

产物登记表落地：无版本字段（版本语义 = 基线版本，ADR-012），类型枚举 + 基线归属 + 相对路径。

---

## 模块结构

```
src/migration/m20251204_000002_artifacts_table.rs   [新]
src/shared/models/artifact.rs                       [新]
src/shared/schema/api.rs                            [改] ArtifactOut
src/shared/models/mod.rs                            [改] pub mod artifact;
src/migration/mod.rs                                [改] 注册迁移
```

---

## 核心定义

```rust
// ── 迁移 ─────────────────────────────────────────────────────────────
// CREATE TABLE IF NOT EXISTS artifacts (
//   id BIGINT PK / project_id BIGINT / baseline_id BIGINT
//   artifact_type TEXT NOT NULL          -- 枚举 snake_case
//   relative_path TEXT NOT NULL          -- workspace 内相对路径（artifacts/… 起）
//   file_name TEXT NOT NULL              -- 展示名（如 需求规格说明书）
//   created_at BIGINT / updated_at BIGINT
// )
// UNIQUE INDEX (baseline_id, artifact_type)   -- 同(基线,类型)唯一，覆盖=更新该行
// INDEX (project_id)

// ── models/artifact.rs ───────────────────────────────────────────────
#[derive(Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, Serialize, Deserialize)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum ArtifactType {
    #[sea_orm(string_value = "srs")]            Specification,   // 需求规格说明书
    #[sea_orm(string_value = "prd")]            Prd,             // PRD 文档
    #[sea_orm(string_value = "user_story")]     UserStory,       // 用户故事文档
    #[sea_orm(string_value = "use_case_set")]   UseCaseSet,      // 用户用例集
    #[sea_orm(string_value = "acceptance")]     Acceptance,      // 验收标准文档（Gherkin）
}
// 附：as_label() → 中文展示名 / as_dir_name() → 归类目录名（需求规格说明书 等）

pub struct Model { id, project_id, baseline_id,
                   pub artifact_type: ArtifactType,
                   pub relative_path: String, pub file_name: String,
                   pub created_at: i64, pub updated_at: i64 }

// ── schema/api.rs ────────────────────────────────────────────────────
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactOut {
    pub id: i64,
    pub baseline_id: i64,
    pub baseline_version_no: i32,   // 联查填充（版本展示 = baseline{n}）
    pub artifact_type: String,
    pub type_label: String,         // 中文类型名
    pub file_name: String,
    pub relative_path: String,
    pub created_at: i64,
    pub updated_at: i64,
}
```

---

## 调用关系

纯类型层。迁移器追加注册。

---

## 设计要点

1. **唯一索引 (baseline_id, artifact_type) 是覆盖语义的物理保证**：同基线同类型在数据库层不可能出现两行，"重复登记"天然是 UPDATE 而非 INSERT
2. **无 version 列**：版本展示经 baseline_version_no 联查，产物版本永远说基线的版本（ADR-012 核心语义）
3. **file_name 与 relative_path 分离**：relative_path 是机器真源（`artifacts/{type_dir}/{日期}-baseline{n}.{ext}`），file_name 是人读展示名，预览卡片标题用它
4. **枚举含中文目录映射**：as_dir_name() 单点维护"类型 → 归类目录名"（用户示例：`artifacts/需求规格说明书/`），避免各处硬编码
