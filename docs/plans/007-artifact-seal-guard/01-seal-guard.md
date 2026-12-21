# 步骤 01：shared——产物闭合守卫（MissingArtifacts + seal 校验）

> 文件：`src/shared/baseline_domain.rs`
> 依赖：无（本计划起点）

---

## 目标

seal_baseline 事务内新增产物齐全校验：open 基线未登记齐 5 类产物 → 新错误 `MissingArtifacts`，基线保持 open（无部分生效）。

---

## 模块结构

```
src/shared/baseline_domain.rs    （仅此一个文件，无新文件）
```

---

## 核心定义

错误变体追加（`BaselineError` 枚举内，`UnconfirmedItems` 之后）：

```rust
/// 产物闭合守卫（ADR-012 修订）：缺这些类型，登记齐全部产物后才能定稿
#[error("缺少产物：{0}，登记齐全部产物类型（五类）后才能定稿")]
MissingArtifacts(Vec<crate::shared::models::artifact::ArtifactType>),
```

Display 需要类型列表可读——为 `Vec<ArtifactType>` 提供中文 label 连接（伪代码，实现放 baseline_domain 内私有辅助或直接在 error 格式化处）：

```rust
// labels = missing.iter().map(|t| t.as_label()).collect::<Vec<_>>().join("、")
```

> 注意：`#[error("...{0}...")]` 直接插 Vec 不会得到中文 label——实现时用 `#[error("缺少产物：{missing}…")]` 具名字段 + 手写 Display，或错误文案在 gateway 层组装（见步骤 02 权衡）。**推荐**：变体携带 `Vec<ArtifactType>`，`#[error]` 属性写简单前缀，完整中文缺项清单由 gateway 409 文案与工具层错误文案组装；领域层 Display 保底可读即可。

seal_baseline 校验逻辑（伪代码，插入点 = 未确认条目检查之后、条目流转之前）：

```rust
// 产物闭合守卫（domain-extra-rule §5）：open 基线本周期登记齐 5 类才放行。
// scope = 本基线登记行（不继承上一周期），每周期必须重新登记全部产物。
let registered: HashSet<ArtifactType> = artifact::Entity::find()
    .filter(artifact::Column::BaselineId.eq(baseline.id))
    .all(&tx)                       // 事务内查询，与状态翻转原子
    .await?
    .into_iter()
    .map(|a| a.artifact_type)
    .collect();
let missing: Vec<ArtifactType> = ArtifactType::iter()   // EnumIter 已派生
    .filter(|t| !registered.contains(t))
    .collect();
if !missing.is_empty() {
    return Err(BaselineError::MissingArtifacts(missing));
}
```

新增 import：

```rust
use strum::IntoEnumIterator;    // 若 EnumIter 来自 strum
// sea_orm 的 DeriveActiveEnum EnumIter 走 sea_orm re-export，按现有 derive 实际来源引入
use crate::shared::models::artifact::{self, ArtifactType};
```

---

## 调用关系

```
gateway(api/questionnaire.rs, 步骤02) ──┐
                                        ├──> baseline_domain::seal_baseline
test（步骤05 直接调用）────────────────┘         │
                                                ├─ 1. open 守卫（既有）
                                                ├─ 2. 条目闭合守卫（既有 UnconfirmedItems）
                                                ├─ 3. 产物闭合守卫（本步骤新增，事务内）
                                                └─ 4. 条目流转 + 快照冻结 + 状态翻转（既有）
```

---

## 设计要点

1. **校验放事务内、条目流转之前**：守卫拒绝时事务回滚，基线保持 open，"无部分生效"语义与 UnconfirmedItems 完全一致（domain-extra-rule §5 永不放行级别）
2. **scope = baseline_id 精确圈定**：登记行天然挂基线（唯一索引 (baseline_id, artifact_type)），"本周期重新登记、不继承上一周期"由查询条件结构性保证，无需额外逻辑
3. **ArtifactType 全集遍历用既有 `EnumIter` 派生**（models/artifact.rs 已 derive），不新造类型清单常量——枚举扩充时守卫自动跟随（ADR-012"后续产物扩充经枚举扩展"）
4. **错误变体携带类型向量而非字符串**：调用方（gateway/测试）可拿到结构化缺项做中文 label 组装与断言 `matches!`
