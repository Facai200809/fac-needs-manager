# 步骤 01：Prototype 枚举与目录搬运登记

> 文件：`src/shared/models/artifact.rs` · `src/shared/artifact_domain.rs`
> 依赖：无

---

## 目标

ArtifactType 新增第六枚举 Prototype，artifact_domain 新增 register_prototype 目录搬运变体（sealed 冻结例外 + 覆盖先清子目录）与 find_prototype 查询助手。

---

## 模块结构

```
src/shared/
├── models/artifact.rs        [改] 枚举 + as_str/parse/as_label/as_dir_name 四处 match 补分支
└── artifact_domain.rs        [改] 新增 PrototypeError→复用 ArtifactError、register_prototype、find_prototype
```

---

## 核心定义

```rust
// artifact.rs —— 四处 match 各补一行
pub enum ArtifactType {
    // ...既有五类...
    /// 产品原型（sealed 基线派生产物，ADR-021；登记走 register_prototype 目录搬运）
    #[sea_orm(string_value = "prototype")]
    Prototype,
}
// as_str: "prototype"；as_label: "产品原型"；as_dir_name: "prototype"（ASCII——路径进预览 URL）
// 注意：parse() 与 as_dir_name 的 match 必须穷尽（无通配分支时编译器强制补齐）

// artifact_domain.rs
/// 原型登记入参：模型落笔目录（workspace 内相对路径）+ 显式指定 sealed 基线
pub struct PrototypeRegisterInput {
    pub source_dir_rel_path: String, // 约定 prototype_work/，由 worker 收口传入
    pub baseline_id: i64,            // sealed 基线（非活跃 open 基线推导）
}

/// 登记原型：目录搬运变体（ADR-021）
/// 守卫链：基线存在且 status=sealed（否则 PrototypeBaselineNotSealed）
///        → 源目录存在且非空（SourceMissing）
///        → 路径越界 InvalidPath（WorkspaceFs 前缀校验）
/// 覆盖：目标 artifacts/prototype/baseline{version_no}/ 先清空再写入（防旧文件残留暴露给预览）
/// 落库：UNIQUE (baseline_id, prototype) 命中 → UPDATE relative_path/updated_at；否则 INSERT
/// 成功 NOTIFY EV_ARTIFACT_UPDATED；fs 先搬后入库（孤儿下次覆盖自愈，与既有 register 同序）
pub async fn register_prototype(
    db: &DatabaseConnection,
    ws: &WorkspaceFs,
    input: PrototypeRegisterInput,
) -> Result<artifact::Model, ArtifactError> { /* 占位 */ }

/// 按基线查原型登记行（gateway 触发/预览、前端切换用）
pub async fn find_prototype(
    db: &DatabaseConnection,
    project_id: i64,
    baseline_id: i64,
) -> Result<Option<artifact::Model>, sea_orm::DbErr> { /* 占位 */ }
```

既有 `register_artifact` 守卫链**零改动**：五类走原链（含 sealed 冻结拒绝）；sealed 例外只存在于 register_prototype 内。

---

## 调用关系

```
worker runner（步骤 06 收口）──→ register_prototype ──→ WorkspaceFs（清目录/逐文件搬运）
                                    │
                                    └──→ artifacts 表 INSERT/UPDATE + EV_ARTIFACT_UPDATED

gateway 步骤 03 ──→ find_prototype（触发校验已有原型 / 预览定位目录根）
```

---

## 设计要点

1. sealed 例外收口在 register_prototype 一处，不碰既有 register 守卫——例外范围最小化（domain-extra-rule §5"唯一口"红线）
2. 覆盖先清子目录是安全要求而非洁癖：预览端点暴露目录内全部文件，残留旧文件 = 预览到已被覆盖的脏页面
3. 目录搬运复用 WorkspaceFs（list + read + write），禁散落 fs 直调（domain-extra-rule §2）；逐文件读写，不做 zip/复制目录
4. baseline_id 显式传入而非"活跃 open 基线"推导——原型登记目标必然是 sealed 基线，与五类登记语义结构性不同，不复用 RegisterInput
5. as_dir_name 用 ASCII：该目录名会出现在预览 URL 的 {*path} 段里，中文目录名逼 URL 编码，无收益
