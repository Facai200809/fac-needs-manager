# 步骤 2：artifact_domain 登记服务 + artifact_registry 工具

> 文件：`src/shared/artifact_domain.rs`、`src/agent/tools/artifact_registry.rs`、`src/agent/tools/mod.rs`
> 依赖：[步骤 1](./01-migration-entity.md)、004 步骤 2（baseline_domain）/ 步骤 4（ToolContext.db）

---

## 目标

登记唯一入口：搬运 + 入库 + 覆盖 + 冻结守卫；artifact_registry 两参工具（路径 + 类型）。

---

## 模块结构

```
src/shared/artifact_domain.rs            [新]
src/shared/mod.rs                        [改]
src/agent/tools/artifact_registry.rs     [新]
src/agent/tools/mod.rs                   [改] 注册（七件 → 八件）
```

---

## 核心定义

```rust
//! 产物登记唯一入口（ADR-012）：搬运 artifacts/{type}/{日期}-baseline{n}.{ext} + 覆盖语义 + sealed 冻结。

#[derive(Debug, thiserror::Error)]
pub enum ArtifactError {
    #[error("当前无进行中的基线（open），产物无处归属")]
    NoOpenBaseline,
    #[error("基线已定稿，产物冻结，不可登记或覆盖")]
    BaselineSealed,
    #[error("源文件不存在：{0}")]
    SourceMissing(String),
    #[error("路径越界或非法：{0}")]
    InvalidPath(String),
    #[error(transparent)]
    Db(#[from] sea_orm::DbErr),
    #[error(transparent)]
    Fs(#[from] anyhow::Error),
}

pub struct RegisterInput {
    pub source_rel_path: String,      // 模型自由落笔路径（workspace 内相对路径）
    pub artifact_type: ArtifactType,
}

/// 唯一登记入口（同事务：fs 搬运后入库/覆盖）：
///   1. 守卫：active_baseline → None 则 NoOpenBaseline；open 基线才可登记（sealed 冻结）
///      （覆盖守卫按登记行的基线状态再验一次：BaselineSealed）
///   2. 校验源文件存在（WorkspaceFs::read 前置 stat）；路径经 WorkspaceFs 前缀校验（红线 §2）
///   3. 目标名 = artifacts/{type_dir}/{YYYY年M月D日}-baseline{version_no}.{源扩展名}
///   4. 搬运：读源 bytes → 写目标路径 → 删源文件
///   5. 入库/覆盖：按 (baseline_id, artifact_type) 查登记行
///        有 → 更新 relative_path/updated_at（覆盖）   无 → 插入新行
pub async fn register_artifact(db: &DatabaseConnection, ws: &WorkspaceFs,
    project_id: i64, input: RegisterInput) -> Result<artifact::Model, ArtifactError>;

/// 列表（按项目，联查基线 version_no，updated_at 降序；前端按类型分组渲染）
pub async fn list_artifacts(db: &DatabaseConnection, project_id: i64)
    -> Result<Vec<ArtifactOut>, ArtifactError>;

/// 预览读源（gateway 文件接口内核）：WorkspaceFs 读 bytes + content-type 推断
pub async fn read_artifact_file(ws: &WorkspaceFs, relative_path: &str)
    -> Result<(Vec<u8>, &'static str), ArtifactError>;
```

```rust
// ── agent/tools/artifact_registry.rs ─────────────────────────────────
// input_schema: {
//   path: string（必填，workspace 内相对路径，生成产物后调用），
//   artifact_type: "srs"|"prd"|"user_story"|"use_case_set"|"acceptance"（必填）
// }
// call: artifact_domain::register_artifact(db, ws, ctx.project_id, …)
//   Ok  → ok(JSON{artifactId, baselineId, versionNo, finalPath, typeLabel})
//         content 文案：产物已归档至 open 基线 N；sealed 后不可再改
//   Err(NoOpenBaseline)   → error("无 open 基线…产物需在变更周期内登记")
//   Err(BaselineSealed)   → error("基线已定稿，产物冻结…")
//   Err(SourceMissing)    → error("源文件不存在…先落盘再登记")
//   其余 → error(错误串)
// ToolRegistry::v1() 追加注册（共八件）
```

---

## 调用关系

```
LLM tool_call(artifact_registry) ─► Tool::call ─► artifact_domain::register_artifact
                                                    │ 守卫: baseline_domain::active_baseline
                                                    │ 搬运: WorkspaceFs read/write/delete（红线 §2）
                                                    │ 入库: artifacts 表 upsert（唯一索引兜底）
gateway GET /artifacts        ─► list_artifacts
gateway GET /artifacts/{aid}/file ─► read_artifact_file
```

---

## 设计要点

1. **目标 = open 基线（与用户"仅未闭合可覆盖"语义一致）**：登记发生在变更周期内，seal 时最后一版随快照定格为留档；sealed 后 registry 一律拒绝，产物的"不可篡改历史"与快照同级
2. **覆盖 = 替换文件 + 更新登记行**：文件级历史不保留（ADR-012 已接受——草稿非资产，追溯走基线快照与变更链）；更新前无需备份
3. **同事务约束的取舍**：fs 搬运不参与 DB 事务，顺序定为"先搬运后入库"——搬运成功入库失败会留下孤儿文件（可接受，下次覆盖自愈）；入库成功而搬运失败不可能发生（先搬后写）
4. **源路径不校验 artifacts/ 前缀**：模型自由落笔（docs/、drafts/ 均可），只经 WorkspaceFs 越界校验——归口责任在 registry，不在模型
5. **tool_result 返回 finalPath**：模型在后续轮次引用最终路径，避免引用已删除的源路径（ADR-011 负面后果的缓解项）
