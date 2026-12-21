# 步骤 02：gateway——定稿卷 submit 的 MissingArtifacts → 409

> 文件：`src/gateway/api/questionnaire.rs`
> 依赖：[步骤 01](./01-seal-guard.md)（MissingArtifacts 变体）

---

## 目标

用户提交定稿确认卷触发 seal 时，缺产物 → 409 回问卷页签，文案列出缺失产物中文名，答卷本身照常提交（与 UnconfirmedItems 同语义）。

---

## 模块结构

```
src/gateway/api/questionnaire.rs    （submit 端点 seal 分流段，L354-379 附近）
```

---

## 核心定义

在现有 `match seal_baseline(...)` 分流中，`UnconfirmedItems` 分支之后追加专门分支（伪代码）：

```rust
Err(BaselineError::MissingArtifacts(missing)) => {
    // 缺项中文化：ArtifactType::as_label 单点维护，gateway 不硬编码类型名
    let labels = missing.iter().map(|t| t.as_label()).collect::<Vec<_>>().join("、");
    return Err((
        StatusCode::CONFLICT,
        format!("答卷已提交，但基线未定稿：产物未登记齐（缺：{labels}）；\
                 Agent 将继续产出并登记产物，登记齐后可重新发起定稿确认"),
    ));
}
```

既有的兜底 `Err(e) => ...` 分支保持不动（AlreadySealed 等仍走兜底）。

---

## 调用关系

```
POST /api/projects/{id}/questionnaires/{round_id}/submit
  └─ round.purpose == BaselineSeal
       └─ baseline_domain::seal_baseline
            ├─ Ok(b)                    → 202（既有）
            ├─ UnconfirmedItems(n)      → 409 既有文案（既有）
            ├─ MissingArtifacts(missing) → 409 缺项文案（本步骤新增）
            └─ 其他                     → 409 兜底（既有）
```

---

## 设计要点

1. **409 而非 4xx 其他码**：答卷提交本身成功（round=submitted、联动 Resume 已入队），"业务冲突但请求有效"沿用 UnconfirmedItems 既有语义，前端问卷页签错误展示通道零改动
2. **中文 label 走 `as_label()` 单点**：不硬编码"需求规格说明书"等字符串，枚举扩充时自动跟随（coding-rule §7 复用）
3. **文案引导闭环**：明确"答卷已提交 + 未定稿原因 + Agent 后续动作"，与 UnconfirmedItems 文案结构对齐，模型可据此继续产出产物
