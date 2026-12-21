# 步骤 07：历史问卷摘要注入新 run（Q3 决议：v1 就做）

> 文件：`src/worker/questionnaire.rs`（追加读侧聚合）、`src/worker/runner.rs`（修改 Start 分支）
> 依赖：[步骤 04](./04-worker-questionnaire-writer.md)；可与 05/06/09 并行

---

## 目标

新一轮 Start 时，把历史问卷结论（已提交轮次的问答）压缩为"已知信息摘要"注入上下文，避免 Agent 重复提问浪费 HITL 轮次（ADR-009 Q3）。

---

## 模块结构

```
src/worker/questionnaire.rs  [追加] summarize_answered（读侧聚合）
src/worker/runner.rs         [修改] build_session 增参 + Start 分支注入
```

---

## 核心定义

```rust
// questionnaire.rs 追加
/// 聚合已提交问卷为摘要文本（created_at 升序）；无已提交轮次返回 None
/// 格式：每行 "问题：答案"（skipped 记 "（用户跳过）"），轮次间空行分隔
/// 截断上限 SUMMARY_MAX_CHARS（常量，如 4000 字符；超出按最近轮次优先保留）
pub async fn summarize_answered(
    db: &DatabaseConnection,
    project_id: i64,
) -> anyhow::Result<Option<String>>

pub const SUMMARY_MAX_CHARS: usize
```

```rust
// runner.rs
// build_session 增参：
fn build_session(
    deps: &WorkerDeps,
    project_id: i64,
    start_batch: i32,
    prior_answers_digest: Option<String>,   // 新增
) -> Session
// digest 非空时追加到 SYSTEM_PROMPT 末尾：
//   "\n\n以下是本项目此前问卷已确认的客户回答（避免重复提问）：\n{digest}"

// Start 分支（run_one）：
let digest = questionnaire::summarize_answered(&deps.db, project_id).await?;
let mut session = build_session(deps, project_id, batch, digest);
```

---

## 调用关系

```
Start job ─▶ summarize_answered（读 questionnaire_items，submitted 轮）
         ─▶ build_session（digest 追加 system prompt）
         ─▶ LoopEngine.run（system prompt 运行时注入，不落库——现有语义不变）
Resume job ─▶ 不注入（tool_result 已含本轮答案，重复注入浪费 token）
```

---

## 设计要点

1. **只注入 Start**：Resume 场景答案已在 tool_result 里；摘要只服务"新对话轮次不再重复提问"。
2. **system prompt 运行时注入不落库**：与现有 SYSTEM_PROMPT 语义一致（checkpoint 恢复时防御性剔除首条 system 消息，见 store.rs），每次 Start 重新计算，无持久化负担。
3. **截断上限**：问卷轮次可能很多，摘要超限按"最近优先"截断（旧结论已被新轮次覆盖的概率高）；上限常量化便于调参。
4. **skipped 记"（用户跳过）"**：与 tool_result 注入口径一致（Q4），Agent 可识别未答项决定是否追问。
5. **不依赖 agent 模块改动**：注入点在 worker（build_session 组装 system prompt），agent 侧零改动，符合依赖方向。
