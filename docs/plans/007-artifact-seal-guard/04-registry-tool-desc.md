# 步骤 04：agent——artifact_registry 工具描述同步

> 文件：`src/agent/tools/artifact_registry.rs`
> 依赖：无（可与步骤 01/02/03 并行）

---

## 目标

工具 description 补充"五类齐全是基线定稿前置条件"，让模型在工具视角也知道闭合约束（system prompt 之外的第二触点）。

---

## 模块结构

```
src/agent/tools/artifact_registry.rs    （ToolSpec::description，L24-27）
```

---

## 核心定义

改造前：

```rust
description: "登记产物文档到当前进行中的基线（归属与版本由服务端推导）。\
    在生成文档文件落盘到工作空间后调用；同类型重复登记会覆盖旧版。\
    基线定稿（sealed）后产物冻结，不可登记。"
```

改造后（追加一句，保持原文）：

```rust
description: "登记产物文档到当前进行中的基线（归属与版本由服务端推导）。\
    在生成文档文件落盘到工作空间后调用；同类型重复登记会覆盖旧版。\
    基线定稿（sealed）后产物冻结，不可登记。\
    五类产物（srs/prd/user_story/use_case_set/acceptance）全部登记齐全是基线定稿的前置条件，\
    定稿确认前请自查是否缺类。"
```

---

## 调用关系

```
ToolRegistry::specs() → LLM（工具描述注入）
artifact_registry::call → artifact_domain::register_artifact（不变）
```

仅改静态描述字符串，工具行为、input_schema、错误引导分支全部不动。

---

## 设计要点

1. **工具描述是模型的第二记忆触点**：长会话中 system prompt 权重衰减，工具描述在每次工具选择时都会被模型看到，闭合前提放在这里命中率最高
2. **只加一句，不重写**：现有描述已覆盖搬运/覆盖/冻结语义，追加最小增量，避免描述膨胀稀释关键信息
3. **错误引导分支不动**：缺类拒闭合发生在 seal 环节（定稿卷 409），不在 registry 调用环节——registry 无需新增 MissingArtifacts 相关错误分支
