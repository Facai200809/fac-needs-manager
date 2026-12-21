# 步骤 04：测试更新与核对

> 文件：`src/test/shared/prototype_prompt.rs`（改）；`src/test/worker/prototype_run.rs`（核对，预期零改动）
> 依赖：[步骤 01](./01-seeds-design-system.md)、[步骤 02](./02-prompt-visual-constraint.md)

---

## 目标

纯内存用例钉住新契约：种子清单含 design.css、提示词含视觉硬约束与搬运指令、旧自限表述归零。

---

## 核心定义（用例级伪代码）

### src/test/shared/prototype_prompt.rs

```rust
// system_prompt_contains_prd_indexes_and_methodology 追加断言：
assert!(prompt.contains("design.css"),         "视觉基线文件指引");
assert!(prompt.contains("组件类"),             "只用种子组件类硬约束");
assert!(prompt.contains("禁止自造配色"),        "禁自造样式硬约束");
assert!(prompt.contains("布局纪律"),           "布局方法论段在场");
// 旧表述归零（反断言）：
assert!(!prompt.contains("不做视觉高保真"), "自限表述必须清除");
assert!(!prompt.contains("中性默认样式"),   "自限表述必须清除");

// write_seeds_materializes_all_seed_files：种子清单追加 "design.css"；
// 并断言 design.css 含设计 token 锚点（如 "--sidebar"）与组件类锚点（如 ".card"、".btn"），
// 骨架页（base/page-list）含 <link ... design.css> 引用且不含 <style> 内联段
```

### src/test/worker/prototype_run.rs（核对）

```
断言 prompt.contains("_seeds") 与"种子不进原型产物目录"对新种子集天然成立 → 预期零改动；
若核对发现 design.css 搬运登记相关的连带断言需求，仅允许最小追加，不改既有断言语义
```

---

## 设计要点

1. **反断言钉死废弃红线**：旧自限表述用 `!contains` 断言，防止将来提示词改写时回潮
2. **种子内容断言选结构性锚点**（token 变量名/类名/link 标签），不锁 CSS 具体值——样式调优不该被迫改测试
