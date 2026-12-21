# 步骤 03：周期物化（copy-on-open）+ pending/seal 新口径

> 文件：`src/shared/baseline_domain.rs`
> 依赖：[02](./02-state-machine.md)（baselined 已无出边，副本置 confirmed 不依赖重开边）

---

## 目标

开新基线时在同一事务内整集物化上一 sealed 基线的未删条目（副本 confirmed、继承 origin_id/version、sources 随行）；pending_count 与 seal 校验收窄到 open 基线条目集；snapshot 注入 origin_id、diff_from 按 origin_id 匹配。

---

## 模块结构

```
src/shared/
└── baseline_domain.rs   ← create_baseline（物化事务）/ pending_count / seal_baseline / ensure_initial_baseline
```

---

## 核心定义

```rust
/// 快照条目（seal 事务内冻结；注入 origin_id 供跨基线 diff 匹配）
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotEntry {
    pub id: i64,
    pub origin_id: i64,
    pub title: String,
    pub story: String,
    pub acceptance_criteria: Value,
    pub version: i32,
}

// create_baseline：签名不变（调用方 agent 工具 baseline_create / 步骤 05），内部扩展：
//   1. 原守卫不变：无 open 基线才允许创建，version_no = 最新 version_no + 1
//   2. 同事务物化：
pub async fn materialize_from_latest_sealed(
    tx: &DatabaseTransaction,
    project_id: i64,
    new_baseline_id: i64,
) -> Result<u64 /* 物化条目数 */> {
    // a. 查最新 sealed 基线（project_id 相同、status=sealed、version_no 最大）
    //    无 sealed 历史（首个周期后必有）→ 返回 0，不报错
    // b. 查该基线全部未删条目（requirements.baseline_id = sealed.id 且 deleted_at IS NULL）
    // c. 逐条插副本：
    //    id = 雪花新 id；baseline_id = new_baseline_id
    //    origin_id = 源行.origin_id（链首继承）；status = Confirmed
    //    version = 源行.version（跨周期顺延，B2）；title/story/acceptance_criteria 原样
    // d. 复制 sources：requirement_sources 按源行 requirement_id 查出 → 新行挂副本 id
    //    （kind/quote/ref_id 原样，created_at = now）
}
//   3. 事务内任一环节失败 → 整体回滚（无半物化状态，ADR-011 负面后果缓解）

// pending_count：口径从"项目全量未删 ∉ {confirmed, baselined}"收窄为
//   "open 基线条目（baseline_id = open.id）中 status = drafted 的数量"
pub async fn pending_count(db: &DatabaseConnection, project_id: i64) -> Result<i64> { /* ... */ }

// seal_baseline：校验与流转 scope 同步收窄
//   1. 校验：open 基线内未删条目全部 status = confirmed（出现 drafted → UnconfirmedItems(n)）
//      baselined 不会出现在 open 基线（副本置 confirmed，物化后未动过的行本就是 confirmed）
//   2. 流转：open 基线内 confirmed 条目逐个 transition → baselined
//   3. 快照冻结：open 基线内全部未删条目 → Vec<SnapshotEntry>（含 origin_id）→ snapshot
//   4. diff_from：与上一 sealed 基线快照按 origin_id 匹配 → added/removed/updated
//      （added = 新 origin_id；removed = 旧有新无——retire 不复制所致；updated = origin 同但 version 变）
```

---

## 调用关系

```
agent tools::baseline_create ──► baseline_domain::create_baseline ──► materialize_from_latest_sealed（同事务）
gateway::questionnaire submit（定稿确认卷）──► baseline_domain::seal_baseline ──► state::transition × N
gateway::baselines（列表/详情）──► list_with_progress / get_with_progress ──► pending_count
```

---

## 设计要点

1. **物化与建周期同事务**：副本行与空基线行原子生效——出现"有基线无条目"的中间态会让只读守卫把资产锁死（条目只读守卫按 open 基线判定，空 open 基线 = 全项目只读）。
2. **副本置 confirmed 而非 drafted**：未动过的行不阻塞新周期 seal（闭合判据 = 无 drafted），这是物化模型消解 seal 死循环的关键；用户对副本的"回退/修改/废弃"动作才把它变成待处理。
3. **retire 不复制即"废弃终态"**：removed 在 diff 中自然出现，无需额外墓碑；客户反悔要回 = 新增条目（新 origin_id）。
4. **ensure_initial_baseline 不物化**：基线 #1 建于项目创建时，天然无 sealed 历史，物化函数对空历史返回 0 的分支覆盖它。
5. **snapshot 保留 + origin_id 注入（B4）**：行级冻结后快照严格可现算，但保留它 seal 成本仅一行 JSON，且 diff UI 兼容现状；entry 结构变更需同步 database-contract 对 snapshot 内容的描述。
