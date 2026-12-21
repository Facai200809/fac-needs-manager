# 步骤 6：代答闭合工具 + 未闭合问卷上下文注入

> 文件：`src/agent/tools/questionnaire_answer.rs`（新） · `src/agent/tools/mod.rs` · `src/worker/questionnaire.rs` · `src/worker/runner.rs`
> 依赖：[步骤 1](./01-foundation.md)（answer_source）· [步骤 2](./02-questionnaire-domain.md)（close_items 领域服务）

---

## 目标

打通 ADR-017 决策 3 的双通道：① Start 上下文注入 collecting 轮未闭合条目（模型知道悬着什么）；② 新工具 `questionnaire_answer`（模型判断新输入能回答时，闭合条目，答案来源标记 meeting）。工具闭合只动 item，round 自动收口后不触发联动（执行者就是当前 run 的模型，上下文天然在场）。

---

## 模块结构

```
agent/tools/questionnaire_answer.rs   ← 新工具（ToolRegistry 注册即接入）
worker/questionnaire.rs               ← summarize_open_rounds 聚合（与 summarize_answered 并列）
worker/runner.rs                      ← Start digest 装配点扩展 + build_session 提示词
```

---

## 核心定义

```rust
// ── agent/tools/questionnaire_answer.rs（新）──

pub struct QuestionnaireAnswer;

// spec:
//   name: "questionnaire_answer"
//   description: "闭合未回答的问卷条目。当新进来的输入（如会议内容）已能回答某条
//     待澄清问题时调用，避免重复向用户提问。仅 status=unanswered 的条目可闭合，
//     闭合不可撤销。答案必须直接来自输入内容，不得臆造。"
//   input_schema: {
//     roundId: integer（必填，问卷轮次 id——上下文摘要里每轮都带）
//     answers: [{ questionKey: string, answer: string }]（必填，至少一条）
//   }
// call:
//   db = ctx.db()?;  run_id = ctx.run_id()（溯源日志）
//   closures = answers.map(|a| ItemClosure { question_key, answer: Some(a), skip: false, source: Meeting })
//   outcome = questionnaire_domain::close_items(db, ctx.project_id, roundId, &closures)?
//     Err（轮次不存在/非 collecting/key 已终态）→ ToolResult::error(e)（模型可读，可换目标重调）
//   NOTIFY notify_questionnaire_round（新进度）
//   ToolResult::ok(format!("已闭合 {} 条；该问卷轮剩余 {} 条未闭合", outcome.closed_count, remaining))
//     （round_closed 时附"该轮已全部闭合"）
```

```rust
// ── agent/tools/mod.rs ──
// pub mod questionnaire_answer;
// ToolRegistry::v1() 注册 Arc::new(questionnaire_answer::QuestionnaireAnswer)
```

```rust
// ── worker/questionnaire.rs：新增聚合（与 summarize_answered 同文件同风格）──

/// 聚合 collecting 轮未闭合条目（ADR-017 决策 3 内容通道）。
/// 格式：每轮 "【待澄清问卷轮 {round_id}】" 开头（roundId 供工具调用引用），
/// 每条 "问题（key=...）：未答（选项：a / b / c）" 或已答条目 "问题（key=...）：已答 {answer}"；
/// skipped 条目标"（用户跳过）"。超 SUMMARY_MAX_CHARS 最近轮次优先（复用截断骨架）。
/// 无 collecting 轮返回 None。
pub async fn summarize_open_rounds(db, project_id) -> anyhow::Result<Option<String>> { /* ... */ }
```

```rust
// ── worker/runner.rs：Start 分支 digest 装配 ──

// 原：let digest = questionnaire::summarize_answered(&deps.db, project_id).await?;
// 改：已提交摘要 + 未闭合摘要两段拼接（未闭合段在前——"悬着的事"优先级更高）：
//   let answered = questionnaire::summarize_answered(...).await?;
//   let open     = questionnaire::summarize_open_rounds(...).await?;
//   digest = 拼接（都为 None → None）

// build_session 提示词（prior_answers_digest 段落）扩写：
//   "以下是本项目此前问卷已确认的客户回答与当前未闭合的待澄清问题（避免重复提问）：
//    未闭合问题的答案若已能从本轮输入内容中得出，调用 questionnaire_answer 工具闭合；
//    仍需用户表态的才发新问卷。"
```

---

## 调用关系

```
run Start
  └► runner Start 分支
       ├► questionnaire::summarize_answered（既有，已提交轮）
       ├► questionnaire::summarize_open_rounds（新增，collecting 轮未闭合条目）
       └► build_session（提示词指引工具用法）
            └► LoopEngine → 模型看到未闭合清单
                 └► 调 questionnaire_answer（新输入可答时）
                      └► questionnaire_domain::close_items（source=Meeting）
                           └► round 全终态 → round=submitted + NOTIFY（无 run 联动）
```

---

## 设计要点

1. **双通道缺一不可**：只注入不给工具 → 模型知道但不能消化；只给工具不注入 → 模型不知道 roundId/key，无从调用（ADR-017 理由 4）。
2. **roundId 进摘要文本**：工具入参需要 roundId，摘要每轮显式标注（与 summarize_answered 给 requirement_write 溯源 ref_id 的既有做法同哲学）。
3. **工具闭合不联动**：执行者就是当前 run 的模型，条目闭合结果经 close_items 的返回文本回到对话——再拉 Resume/延续 run 是多余的（ADR-017 决策 4 末句）。
4. **复用决策记录**：close_items 复用步骤 02 领域服务（agent 与 gateway 唯一写入口汇聚点）；summarize_open_rounds 复用 summarize_answered 的截断骨架与轮次格式约定，同文件维护。
5. **终态拒绝对模型友好**：close_items 的 Err 文本（哪些 key 已终态）直接作为 ToolResult::error 返回，模型可自行换目标或放弃——不加额外前置查询。
