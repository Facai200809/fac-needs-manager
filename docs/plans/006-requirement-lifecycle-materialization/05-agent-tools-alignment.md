# 步骤 05：Agent 工具语义域对齐

> 文件：`src/agent/tools/requirement_write.rs`、`src/agent/tools/requirement_query.rs`
> 依赖：[04](./04-requirement-domain-user-ops.md)（领域服务新口径）

---

## 目标

requirement_write / requirement_query 两个工具的输入 schema、描述文案与校验对齐三态物化模型；溯源链支持 questionnaire 来源并校验其真实性。

---

## 模块结构

```
src/agent/tools/
├── requirement_write.rs    ← input schema + 工具描述 + sources 校验扩展
└── requirement_query.rs    ← status 过滤枚举收缩 + scope 透传
```

---

## 核心定义

```rust
// ── requirement_write.rs：input sources 条目 schema ──
/// kind 枚举扩展：message | attachment | parser_output | questionnaire
/// kind = questionnaire 时：ref_id = 问卷轮次 id，quote = 答案文本（可含 question_key 前缀）
/// 校验（新增，MissingSource 之外的编造防线）：
//    kind == Questionnaire ⇒ ref_id 必须指向本项目存在且已提交（submitted）的问卷轮
//    校验失败 → 领域错误 QuestionnaireRefInvalid → error 结果进对话纠偏（工具即守卫，ADR-013 模式）

// 工具描述文案更新（system prompt 语义域）：
//   - Add：起始态 drafted，条目挂当前 open 基线；不确定的需求不落条目，先发问卷
//   - Modify：目标 = 当前 open 基线内的 drafted/confirmed 条目；已归档（baselined）条目不可修改，
//     若需变更已定稿内容 → 引导用户确认后开新变更周期（baseline_create）
//   - Retire：不变

// ── requirement_query.rs ──
// status 过滤参数枚举：drafted | confirmed | baselined（删除 raw/clarifying 取值）
// 列表默认 scope：active 基线条目集（领域服务 list_requirements 透传，工具侧零逻辑）
// 已删条目不出现（现有口径不变）；详情仍含 sources（quote 客户原话）
```

---

## 调用关系

```
agent loop ──► requirement_write ──► requirement_domain::write_requirement
                    │                        └─► 问卷轮校验（questionnaire 轮查询，经 shared）
agent loop ──► requirement_query ──► requirement_domain::list_requirements / get_requirement
```

---

## 设计要点

1. **questionnaire 溯源必须校验 ref 真实性**：kind 扩展后模型可以编造轮次 id——溯源链的价值在于"原话可回放"，放行虚假 ref 等于链路造假。校验落在工具层（领域错误转 error 结果进对话），与 ADR-013 "工具即守卫"一致。
2. **描述文案承担状态机教学**：模型不知道 ADR 的存在，`baselined 不可修改 → 开新周期` 的引导必须写在工具描述里，否则模型会反复尝试 Modify 已归档条目并空转。
3. **工具侧零业务逻辑**：scope 收窄、状态校验全部在领域服务（步骤 04），工具只做 schema 与文案适配——两条写通道（Agent/用户）的守卫差异因此不会在工具层重复实现。
