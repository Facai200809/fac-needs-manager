# 步骤 08：P3 旧路径清理（answers 分支移除 + clarifications 冻结聚合）

> 文件：`src/gateway/api/chat.rs`、`src/shared/schema/api.rs`、`src/gateway/api/requirements.rs`
> 依赖：[步骤 06](./06-gateway-submit.md)
> **门禁：步骤 06 落地后，按步骤 10 的 P2 检查单完成 E2E 验证（答案确认注入 tool_result 生效）方可执行本步骤**——G6：未验证新链路不删旧路径。

---

## 目标

移除 `POST /chat` 的 answers 旧路径（Q2 决议：直接移除）；clarifications 冻结、需求详情改从问卷表聚合（Q1 决议：废弃合并）。

---

## 模块结构

```
src/gateway/api/chat.rs        [修改] 删 answers 分支与 answer 块落库
src/shared/schema/api.rs       [修改] 删 AnswerIn、ChatIn.answers
src/gateway/api/requirements.rs[修改] clarifications 段改查问卷表
```

---

## 核心定义

```rust
// chat.rs 清理后：
// - ChatIn 只剩 content / provider / model
// - Resume 分支：无 answers 概念，答复一律走 submit 接口；
//   post_chat 对 waiting run 且纯文本 content 仍走"旧文本注入"路径？
//   —— 否：waiting 时 post_chat 仅接受 content 作为自由文本答复（旧行为保留：
//      文本注入每个挂起调用，落 text 块），结构化答卷已全部由 submit 承接。
//      （保留文本兜底通道是因为用户在输入框自由回复的场景合法存在，与答卷无关）

// schema/api.rs：
// 删除 AnswerIn 与 ChatIn.answers 字段（彻底删除，不留 deprecated 注释尸体）

// requirements.rs：
// ClarificationOut 字段映射改由 questionnaire_items 聚合：
//   question ← item.question / options ← item.options / answer ← item.answer
//   status ← item.status（unanswered→open, answered→answered, skipped→skipped）
//   created_at / answered_at ← item
// 聚合范围：该项目全部 submitted 轮次的 items（时间升序）；按 requirement 过滤属 Q7 决议
//   v1 不做（溯源经 requirement_sources 引用 questionnaire_item.id，反向查询）
```

---

## 调用关系

```
清理前：前端答卷 ──┬─▶ POST /chat(answers) ─▶ answer 块落消息表 ─▶ decisions
                   └─▶ POST /questionnaires/{rid}/submit ─▶ 问卷表 ─▶ decisions
清理后：前端答卷 ────▶ POST /questionnaires/{rid}/submit（唯一答卷通道）
聊天自由文本 ────────▶ POST /chat（text 通道不变）
需求详情 clarifications 段 ─▶ questionnaire_items 聚合（clarification 表冻结不写）
```

---

## 设计要点

1. **门禁即 G6**：新链路 E2E 验证（tool_result 含全部答案）通过前禁删旧路径；验证点是"答满提交 → Resume 后 LLM 收到的 tool_result 含全部答案"（步骤 10 检查单第 5 条）。
2. **文本兜底通道保留**：post_chat 对 waiting run 的纯文本答复是"用户不想用表单直接打字"的合法路径，与答卷机制正交；其落库仍是 text 块（语义为消息而非答案，不违 G4）。
3. **clarification 表冻结不删**：避免破坏性迁移；写入路径本就不存在（ask_user 流程从未使用），冻结后成为死表，数据库契约同步标注（/facai-contract）。
4. **ClarificationOut 字段映射**：DTO 不改形状（前端需求详情消费方零改动），只换数据来源——接口兼容优先。
5. **spec 契约同步**：本步骤涉及 api-contract（chat 判定规则、chat DTO）与 database-contract（新表、clarifications 冻结）变更，落地后运行 /facai-contract 更新 spec/（selfcheck 契约检查项）。同步项还包括：agent-contract 中"ask_user 答复落 Answer 块"条目随本步骤失效；agent-contract ask_user args 条目补 multi_select（现状契约滞后于 ask_user.rs schema）；ARCHITECTURE.md 文件布局与 .agents/pipeline.config.yaml 架构段（新增 worker/questionnaire.rs、shared/events.rs、gateway/api/questionnaire.rs）。
