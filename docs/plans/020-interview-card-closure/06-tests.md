# 步骤 06：测试改造与新增

> 文件：`src/test/agent/interview_answer_tool.rs`（新）、`src/test/agent/interview_question_tool.rs`、`src/test/worker/runner_interview.rs`、`src/test/gateway/interview_api.rs`、`src/test/gateway/interview_sse.rs`、`src/test/shared/interview_domain.rs`
> 依赖：步骤 01–05

---

## 目标

闭合工具全路径覆盖；写表/注入/读取路径断言更新；删除快照推导相关用例。涉及 DB 的测试走 `FDE_TEST_DATABASE_URL`（独立 fnm_test 库，严禁指向开发库——项目重大事故红线）。

---

## 用例清单

```text
interview_answer_tool（新，参照 questionnaire_answer_tool.rs）：
├── 闭合成功：出卡 → interview_answer → 行 status=answered、answer_summary/answered_at 落库
├── answer 为空/缺失 → 整批 error（文案含"答案摘要"）
├── cardId 不存在 / 他项目 → error"题卡不存在"
├── 重复闭合 → error（已闭合）
├── listen / wrap_up 卡闭合 → error（不可闭合状态）
└── 闭合后 NOTIFY 发出（EV_QUESTION_CARD，payload 含 cardId）

interview_question_tool（改造）：
├── 出卡落表断言：行 status/main/follow_ups 与 tool_result JSON 一致且 JSON.id == 行 id
├── listen 卡落表（main 空串）
└── 无 db ctx → error 结果（不 panic）

runner_interview（改造）：
├── interview_open_cards_digest：无卡 None / 多卡按 id 升序、格式含 cardId
├── build_session interview 分支：digest 非空拼入 system prompt（引导语含 interview_answer）
└── questionnaire 模式不受影响（既有断言保留）

interview_api / interview_sse（改造）：
├── GET 历史：表分页 + answered 真实状态 + answer_summary 字段、after 游标语义
├── SSE 回放段 = 未闭合 ask 卡 + 最近 wrap_up；闭合后重放不再含该卡
├── 实时段 NOTIFY {cardId, messageId} → 推整卡 DTO
└── 删除：latest_queue_cards/mark_answered 相关用例（快照推导语义已退役）

interview_domain（shared 纯函数）：
├── QuestionCard serde：id 缺省 0（旧消息兼容）、新 JSON 带 id 往返一致
└── 删除：latest_queue_cards、mark_answered 用例
```

---

## 设计要点

1. **DB 测试库纪律**：凡带 `FDE_TEST_DATABASE_URL` 的测试先确认目标库为独立测试库（事故红线）。
2. **快照推导用例不留墓碑**：语义已从 ADR 层废除，测试同步物理删除。
3. **回填正确性靠 01 步迁移在测试库自动执行后断言**：预插旧格式消息卡 → 触发迁移路径（或直接调迁移 up）→ 断言卡行生成。
