# 步骤 06：submit 答卷接口（校验 + 事务 + 自动拉起 Agent）

> 文件：`src/gateway/api/questionnaire.rs`（追加）、`src/gateway/api/chat.rs`（抽出 decisions 构造）、`src/gateway/mod.rs`（路由）
> 依赖：[步骤 04](./04-worker-questionnaire-writer.md)、[步骤 05](./05-gateway-query-sse.md)

---

## 目标

答卷独立接口：校验答满所有问题 → 事务写答案 → 生成 decisions → 入队 Resume 自动拉起 Agent → NOTIFY。**消息表零写入**；decisions 为空拒绝入队（G6 fail-fast）。

---

## 模块结构

```
src/gateway/api/
├── questionnaire.rs  [追加] POST submit + 校验 + 事务
└── chat.rs           [修改] decisions 构造抽为 pub(crate) 函数供两处复用
src/gateway/mod.rs    [修改] POST 路由
```

---

## 核心定义

```rust
// chat.rs 抽出（原 post_chat Resume 分支逻辑参数化）：
/// 由 run.state.suspendedCalls + [(question_key, answer)] 生成 decisions
/// answer=None 表示该题 skipped（value 注入 "（用户跳过）"，Q4 决议）
pub(crate) fn build_decisions(
    run_state: Option<&serde_json::Value>,
    answers: &[(String, Option<String>)],
) -> anyhow::Result<Vec<serde_json::Value>>

/// 提取某挂起调用可回答的 question_key 列表（原 question_ids_of 泛化）
pub(crate) fn question_keys_of(sc: &serde_json::Value) -> Vec<String>
```

```rust
// questionnaire.rs 追加
/// POST /api/projects/{pid}/questionnaires/{round_id}/submit
pub async fn submit_answers(
    State(state): State<AppState>,
    Path((project_id, round_id)): Path<(i64, i64)>,
    Json(input): Json<SubmitAnswersIn>,
) -> Result<(StatusCode, Json<SubmitAck>), (StatusCode, String)>
```

校验链（顺序执行，任一失败短路）：

| # | 校验 | 返回 |
|---|------|------|
| 1 | 项目存在 | 404 |
| 2 | 轮次存在且 project_id 匹配 | 404 |
| 3 | 轮次 status == collecting | 409（submitted/superseded/invalidated） |
| 4 | 最新 run 存在、status == waiting、轮次 tool_use_ids ⊆ run.state.suspendedCalls 的 toolUseId | 409（run 已不在等待态） |
| 5 | answers 覆盖全部 question_key，无多余 key | 400（附缺失/多余 key 清单） |
| 6 | 非 skip 的 answer 非空白；skip=true 落 status=skipped | 400 |

受理动作（校验全过后）：

```
tx = db.begin()
  ├─ items 逐条写 answer/status/answered_at；附言写 answer_text
  ├─ round → submitted + submitted_at
  ├─ decisions = build_decisions(run.state, [(key, answer or None-for-skip)])
  │    └─ decisions 为空 → bail（事务回滚）→ 400 "无法定位挂起调用"（G6 fail-fast）
tx.commit()
queue.enqueue(Resume { payload: { decisions, provider?, model? } })
  └─ enqueue 失败（补偿）：round 回退 collecting（items 保留答案，前端可重提交）→ 500
notify_event(questionnaire_updated, { roundId, status: "submitted", progress: N/N })
```

---

## 调用关系

```
前端提交 ─▶ submit_answers
             ├─ 校验（shared/models 读）
             ├─ 事务写 items + round（G1 真源）
             ├─ build_decisions（chat.rs 复用，真源从消息块换问卷表）
             ├─ queue.enqueue(Resume)（只经 queue trait，domain-extra-rule §1）
             └─ notify_event ─▶ SSE questionnaire_updated
worker（步骤 04 的 Resume 路径）─▶ decisions 注入 tool_result ─▶ LLM 上下文
```

---

## 设计要点

1. **G6 零丢失三道闸**：① decisions 为空拒绝受理（事务回滚，fail-fast）；② 提交校验要求覆盖全部 question_key，decisions 生成与校验同口径；③ **worker 二次核对（确定性步骤，ADR-009 G6）**：runner Resume 分支在入 run 前校验 decisions 覆盖 run.state.suspendedCalls 的全部 toolUseId，不一致/为空 → 置 run failed + NOTIFY run_failed（error 注明"答卷决策不完整"），不静默跳过——杜绝"答案落库但 Agent 没收到"。
2. **入队失败补偿回退 collecting**：队列 enqueue 与 DB 事务无法原子（queue trait 可能跨实现），入队失败时回退轮次状态让用户重试，答案不丢（items 保留）。
3. **消息表零写入**（G4）：答案唯一真源是问卷表；`POST /chat` 旧 answers 分支在步骤 08 移除，本步骤两者并存（旧路径未删前不产生双写冲突——旧路径写消息块，新路径写问卷表，互不影响）。
4. **decisions 构造复用**：原逻辑在 chat.rs 内联，抽 `build_decisions` 供 post_chat 与 submit 两处调用（同模块 pub(crate)，不跨层下沉）；步骤 08 删 post_chat 的 answers 分支后该函数仅剩 submit 一个调用方。
5. **校验顺序**：先状态后内容——409（轮次/run 状态）优先于 400（内容），避免对已作废轮次报内容错误误导前端。
6. **与 ADR-009 §5.3 的文字偏差注明**：ADR 原文将"入队 Resume"列在"事务内"，实际 queue.enqueue 经 trait 可能跨实现无法入 DB 事务——本计划以"事务提交 + enqueue 失败补偿回退"达成同等语义，落地时在 ADR-009 修订记录追加一行说明。
