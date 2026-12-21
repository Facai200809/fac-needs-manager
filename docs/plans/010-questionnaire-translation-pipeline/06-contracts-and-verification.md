# 步骤 6：契约同步 + 测试补齐 + 验收

> 文件：`spec/database-contract.md`、`spec/api-contract.md`、`src/test/agent/translator_flow.rs`、`src/test/worker/questionnaire_writer.rs`、`src/test/gateway/questionnaire_submit_map.rs`
> 依赖：[步骤 1](./01-display-columns.md)–[05-frontend-display-fallback.md](./05-frontend-display-fallback.md) 全部

---

## 目标

spec 三件套同步（database / api），测试按功能点补齐三个新文件，全量验证收口。

---

## 模块结构

```
spec/
├── database-contract.md   ← questionnaire_items 三新列（含下标对齐契约说明）
└── api-contract.md        ← QuestionnaireItemOut 三新字段；SubmitAnswersIn 不变（注明映射为服务端内部行为）
src/test/
├── agent/translator_flow.rs          ← 翻译者（MockProvider 注入）
├── worker/questionnaire_writer.rs    ← 既有文件追加 display 落库断言
└── gateway/questionnaire_submit_map.rs ← 直映射语义
```

---

## 核心定义（测试用例清单）

```rust
// test/agent/translator_flow.rs（MockProvider 走 resolver override，仿 auditor_flow）：
//   translate_success_maps_one_to_one          // 输出与输入下标一一对应
//   translate_validation_fail_retries_then_none // 题数不符 → 重试 2 次 → Ok(None)
//   translate_escape_option_allowed             // 有选项题末尾追加逃生项通过校验
//   translate_no_option_question_rejects_escape // 无选项题附选项 → 校验拒绝
//   translate_llm_failure_falls_back_none       // 流失败 → Ok(None) 不 Err

// test/worker/questionnaire_writer.rs 追加：
//   suspend_writes_display_columns              // 快照带 display 字段落列
//   suspend_without_translation_keeps_null      // 回退路径 display 列 NULL

// test/gateway/questionnaire_submit_map.rs（含 FDE_TEST_DATABASE_URL 红线：
//   必须指向独立 fnm_test 库，严禁开发库）：
//   selection_answer_maps_to_original_option    // display[i] → options[i]
//   escape_option_passes_through_verbatim       // 「你帮我定」透传
//   free_text_passes_through_verbatim           // 未命中片段透传
//   multiselect_mixed_parts_mapped_and_joined   // 选项+自由输入混合重组
//   legacy_item_without_display_passes_through  // 旧轮 display NULL → 原样落库
//   display_answer_stores_submitted_text        // 回显列存用户原文
```

---

## 调用关系

```
cargo test（全量）
  → selfcheck --fast（模块依赖方向 / 测试归口 / 契约同步检查）
  → /facai-contract 校验 spec 与代码语义一致（database/api 两处变更已同步）
```

---

## 设计要点

1. 契约变更范围刻意收窄：agent-contract 不动（checkpoint / ask_user 协议零改动，ADR-016 决策 1），只动 database 与 api 两处
2. 测试库铁律：submit_map 测试连 FDE_TEST_DATABASE_URL 前必须确认目标是独立 fnm_test 库——2026-12-07 开发库清场事故红线
3. 翻译者测试用 resolver override 注入 MockProvider（与 auditor_flow 同机制），不 mock 网络
4. 验收口径：cargo check / cargo test / selfcheck --fast 三绿 + 前端由用户人肉验收（项目约定，Agent 不启浏览器）；实机验收路径 = 发起新问卷 → 问卷面板呈现人话题面 → 点选提交 → 回显卡片人话版 → 需求条目仍专业
