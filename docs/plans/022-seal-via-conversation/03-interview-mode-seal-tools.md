# 步骤 03：interview 模式挂载 ask_user + baseline_seal 工具

> 文件：`src/agent/tools/mod.rs`、interview 模式系统提示词（定义于 agent 层 mode prompt 组装处，编码时按 `ToolRegistry::interview` 同文件/邻近文件定位）
> 依赖：[步骤 01](./01-backend-remove-seal-job.md)

---

## 目标

interview 模式 ToolRegistry 补挂 `AskUser` 与 `BaselineSeal`，使访谈项目也能走"出确认卷 → 用户确认 → 工具闭合"的对话管线；系统提示词若有"不定稿"类约束同步放开。

---

## 模块结构

```
src/agent/tools/mod.rs
├── ToolRegistry::v1()         [不改] chat/questionnaire 模式（ask_user + baseline_seal 已挂）
└── ToolRegistry::interview()  [改] 追加 Arc::new(ask_user::AskUser) + Arc::new(baseline_seal::BaselineSeal)
```

---

## 核心定义

```rust
// ToolRegistry::interview() 追加（与 v1() 同款注册，无特化）：
//   Arc::new(ask_user::AskUser)        // purpose=ask / baseline_seal 全模式统一
//   Arc::new(baseline_seal::BaselineSeal) // 确认卷守卫查 questionnaire_round，mode 无关
```

已验证的复用前提（探索结论）：

- `ask_user` 支持 `purpose=baseline_seal`（出定稿确认卷），调用 `audit_domain::gate_status` 做软提示，不硬拒
- `baseline_seal` 确认卷守卫 = 查 `questionnaire_round` 表 `purpose=BaselineSeal AND status=Submitted AND baseline_id` 匹配，**与项目 mode 无关**——挂载即可用，零新机制
- 问卷落库（questionnaire_round）与翻译管道均 mode 解耦

---

## 调用关系

```
interview run ──→ 模型调 ask_user(purpose=baseline_seal) ──→ HITL 挂起 waiting
                 （前端 interview 右栏渲染确认卷，见步骤 04）
                        │ 用户确认提交
                        ▼
              模型调 baseline_seal ──→ 确认卷守卫（通过）→ 内联审计
                 ├─ OpenGaps → 缺口清单 tool_result → 模型迭代（出题/改稿）→ 重调
                 └─ AllClosed → seal_baseline 事务 → EV_BASELINE_SEALED
                       └─ UnconfirmedItems → EV_SEAL_BLOCKED 紫卡
```

---

## 设计要点

1. **全模式统一守卫**：确认卷守卫不再有 interview 豁免分支（初版直触发曾豁免，已废除），防模型擅自闭合的语义全模式一致。
2. **系统提示词核对**：interview 模式 prompt 若含"基线定稿由一级交付在看板完成"类表述需改为"定稿经 ask_user 出确认卷、用户确认后调 baseline_seal"；若无相关表述则不动。
3. **审计缺口的迭代引导**：工具返回的缺口清单文案已含"补充条目覆盖"指引，模型可调 requirement_write 改稿或 ask_user 出题消化——无需新工具。
4. **测试**：新增 interview 模式全链路用例（挂载断言 + MockProvider 审计全闭合 → 出卷 → 提交 → 闭合成功），归口 `src/test/agent/`。
