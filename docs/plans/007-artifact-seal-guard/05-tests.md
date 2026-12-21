# 步骤 05：测试——fixture + 既有用例适配 + 守卫新用例

> 文件：`src/test/common/mod.rs` + 5 个既有测试文件
> 依赖：[步骤 01](./01-seal-guard.md)、[步骤 02](./02-gateway-conflict.md)

---

## 目标

1. 守卫加入后，所有既有的 `seal_baseline` 调用点（产物为空）会全部失败——统一补产物种子
2. 新增守卫用例：缺类拒闭合 / 全齐放行 / 每周期重新登记 / 定稿卷 409 缺项文案

---

## 模块结构

```
src/test/
├── common/mod.rs                    [增] seed_all_artifacts 复用 fixture
├── shared/baseline_domain.rs        [改+增] seal 调用点补种子；新增 3 个守卫用例
├── shared/requirement_domain.rs     [改] 2 处 seal 前补种子
├── shared/artifact_domain.rs        [改] 2 处 seal 前补种子
├── gateway/requirements_api.rs      [改] seal 前补种子
└── gateway/baseline_seal_flow.rs    [改+增] seed_seal_round 补种子；新增 409 用例
```

---

## 核心定义

### 复用 fixture（src/test/common/mod.rs 追加）

```rust
/// 为指定 open 基线登记齐全部 5 类产物（守卫用例/既有 seal 用例的产物种子）。
/// 独立临时 workspace，源文件随写随登记，路径互不干扰。
pub async fn seed_all_artifacts(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
) -> Vec<crate::shared::models::artifact::Model> {
    // 1. 构造临时 WorkspaceFs（参照 test/shared/artifact_domain.rs 的 test_ws）
    // 2. for t in ArtifactType::iter()：ws.write(format!("docs/{t.as_str()}.md"), 内容)
    //    → artifact_domain::register_artifact(db, &ws, project_id, RegisterInput { ... })
    // 3. 返回登记行向量（断言用）
    // 伪代码占位——不写实现
}
```

> fixture 落 `test/common` 而非各测试文件内联：5 个文件都要用，避免复制粘贴式屎山（coding-rule §7）。fixture 内部走 `register_artifact` 真实入口而非裸插 artifacts 行——种子路径与生产路径一致，未来登记逻辑变更时 fixture 自动跟随。

### 既有调用点适配清单（全部改为 seal 前 `seed_all_artifacts(&db, project_id)`）

| 文件 | 位置 | 用例 |
|------|------|------|
| src/test/shared/baseline_domain.rs | L99 / L111 / L127 / L191 / L261 / L275 / L294 / L314 / L329 / L345 / L381 附近 | 空基线可定稿、version 顺延、物化、快照 diff、seal 死循环消解等 |
| src/test/shared/requirement_domain.rs | L176 / L367 | 确认流转、baselined 终态禁写相关 |
| src/test/shared/artifact_domain.rs | L150（BaselineSealed 用例）/ L215（覆盖后 seal） | sealed 冻结、覆盖语义 |
| src/test/gateway/requirements_api.rs | L286 | 看板/条目 API 的 seal 前置 |
| src/test/gateway/baseline_seal_flow.rs | `seed_seal_round`（L148，confirmed=true 的成功用例） | 定稿链路；UnconfirmedItems 409 用例（confirmed=false）无需种子（条目守卫先挡） |

> 适配口径：**在哪个基线上 seal 就给哪个基线登记**——fixture 按当前活跃 open 基线登记，跨周期用例（v1 seal → v2 seal）每个周期各调一次。

### 新增守卫用例（src/test/shared/baseline_domain.rs 追加）

```rust
/// 守卫 1：缺类拒闭合——登记 4 类（缺 acceptance）→ MissingArtifacts 且基线仍 open
///   断言 matches!(err, BaselineError::MissingArtifacts(m) if m.len() == 1 && m[0] == Acceptance)
///   断言 seal 后重新查基线 status == Open（无部分生效）
///
/// 守卫 2：全齐放行——seed_all_artifacts 后 seal 成功，status == Sealed
///
/// 守卫 3：每周期重新登记——v1 登记齐并 seal → create v2（不登记）→ seal v2
///   → MissingArtifacts（不继承上一周期）；v2 补 seed_all_artifacts → seal 成功
```

### 定稿链路新用例（src/test/gateway/baseline_seal_flow.rs 追加）

```rust
/// submit 定稿卷但产物缺类 → 409 且文案含缺失产物中文名 + 答卷照常提交（round=submitted）
///   + 基线仍 open + 联动 Resume 照常入队（与 UnconfirmedItems 409 用例同断言面）
```

---

## 调用关系

```
seed_all_artifacts（test/common）
  └─ 调 artifact_domain::register_artifact（生产入口）
       └─ 依赖 active open 基线（各用例先 ensure_initial_baseline / create_baseline）

既有 seal 调用点 ──(seal 前插一行)──► seed_all_artifacts
新守卫用例 ──► 缺类/全齐/跨周期三断言面
```

---

## 设计要点

1. **既有用例改种子而非放宽守卫**：守卫是"永不放行"红线（domain-extra-rule §5），测试适配方向是让用例满足新前置条件，不是给守卫开洞
2. **守卫顺序可被测试钉住**：UnconfirmedItems 409 用例不补产物仍应返回"未确认条目"文案——若实现把产物守卫放在条目守卫之前，该用例文案会变化，测试天然防回归（实现按步骤 01 顺序：条目守卫在前）
3. **跨周期用例覆盖"副本冗余允许"决策语义**：v2 周期对同类型重新登记生成新文件（baseline2 后缀），v1 产物文件不动——守卫 3 的补登记步骤顺带验证文件隔离
4. **DB 用例跑活体库**（FDE_TEST_DATABASE_URL），沿用 `connect_test_db` 串行清场机制，无新增表
