# 步骤 05：测试断言更新

> 文件：`src/test/worker/prototype_run.rs`、`src/test/shared/prototype_prompt.rs`
> 依赖：[步骤 03](./03-system-prompt-rewrite.md)、[步骤 04](./04-runner-and-register-check.md)

---

## 目标

两处测试的种子相关断言从 design.css 体系切换到 Tabler 体系；新增 assets 落盘断言。

---

## 核心定义（断言变化清单）

`src/test/shared/prototype_prompt.rs`（纯函数单测）：

```rust
// 旧断言（全部移除）：
//   prompt.contains("design.css")、"_seeds/design.css 复制"、组件类相关表述
// 新断言：
assert!(prompt.contains("_seeds"), "种子路径指引在场");
assert!(prompt.contains("assets/css/tabler.min.css"), "资产引用约定在场");
assert!(prompt.contains("最相近的骨架派生"), "白名单派生纪律在场");
assert!(prompt.contains("禁止自造类名"), "类名白名单硬约束在场");
assert!(!prompt.contains("design.css"), "旧种子表述清零");
// 文件头注释：视觉基线硬约束（ADR-022）→（ADR-023）
```

`src/test/worker/prototype_run.rs`（DB 集成，fnm_test 库）：

```rust
// 移除旧断言：
//   ws.exists("_seeds" 路径下 design.css 复制相关)
//   "种子目录不进原型产物目录" 中的 _seeds 断言语义保留、路径不变
// 新增/改造：
assert!(ws.exists("prototype_work/assets/css/tabler.min.css"), "资产由系统直落");
assert!(!ws.exists("artifacts/prototype/baseline1/_seeds"), "骨架不进产物目录（保留）");
assert!(ws.exists("artifacts/prototype/baseline1/assets/css/tabler.min.css"),
        "assets 随搬运进产物目录（产物自包含）");
// 系统提示词断言同步：PRD 全文在场/索引段在场保留，design.css 表述断言移除，
// 追加 tabler 资产引用与白名单纪律断言
```

---

## 调用关系

测试直接调 `run_one`（现有 harness）与 `build_prototype_system_prompt`，无新 harness；mock provider 的 step_write 场景不变（模型行为模拟与种子体系无关）。

---

## 设计要点

1. **断言跟着契约走不跟着实现走**：只断言可观察产物（assets 落盘位置、提示词关键纪律句、搬运结果），不断言内部常量名——给后续换资产版本留余地
2. **"种子目录不进产物目录"是行为红线**：该断言语义保留，防止骨架文件污染基线产物快照
