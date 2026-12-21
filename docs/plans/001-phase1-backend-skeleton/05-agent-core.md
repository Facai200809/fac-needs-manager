# 步骤 05：agent 核心循环与 HITL 中断恢复

> 文件：`src/agent/`（session.rs / store.rs / loop_engine.rs / provider.rs）
> 依赖：[步骤 01](./01-crate-scaffold.md)、[02](./02-models-migrations.md)、[04](./04-queue-trait.md)

---

## 目标

从 fac-ai-rs 拷贝裁剪 agent 核心三件（session / store / loop_engine），跑通 tool-calling 循环 + HITL 挂起/恢复 + 崩溃恢复。

---

## 模块结构

```
src/agent/
├── mod.rs            登记 + LoopOutcome 等对外类型
├── session.rs        Session / RunStatus / SuspendedCall   ← 拷贝 fac-ai-rs src/agent/session.rs 裁剪
├── store.rs          CheckpointDelta / CheckpointRestore / load_checkpoint / persist_step
│                                                            ← 拷贝 src/agent/store.rs，落 agent_runs 表
├── loop_engine.rs    run 主循环：恢复→循环→挂起/终止→持久化   ← 拷贝 src/agent/loop_engine.rs 裁剪
└── provider.rs       LLM 流式调用封装（genai）
```

拷贝裁剪清单（ADR-002）：剥离 skills / MCP / memory / compaction 摘要 / 取消令牌 / 多租户（tenant_id）；conversation_id → project_id；预算字段保留（batch/turn/cost）。

---

## 核心定义

```rust
// session.rs（RunStatus / SuspendedCall 原样保留）
pub enum RunStatus { Running, Waiting, Done }

#[derive(Serialize, Deserialize)]
pub struct SuspendedCall {
    pub tool_use_id: String,   // LLM 分配的调用 ID
    pub tool_name: String,     // v1 只会是 ask_user
    pub args: Json,            // {questions: [...]}（步骤 06 定义）
}

pub struct Session {
    pub id: String,
    pub project_id: i64,
    pub config: SessionConfig,          // system_prompt / workspace_root / max_turns / max_cost_cny
    pub history: ConversationHistory,
    pub budget: Budget,
    pub workspace: PathBuf,             // WorkspaceFs::open 派生的项目根
    pub run_status: RunStatus,
    pub suspended_calls: Vec<SuspendedCall>,
    pub restored: Option<CheckpointRestore>,
    /* 拷贝后按上表裁剪 */
}

// store.rs（CheckpointDelta/Restore 原样保留，落库目标改为 agent_runs 表）
pub struct CheckpointDelta {
    pub messages: Vec<(Message, Option<i32>, Option<i32>)>,
    pub tool_executions: Vec<ToolExecRecord>,
    pub status: &'static str,
    pub batch: i32, pub turn: i32, pub total_turns: i32,
    pub cost_cny: f64,
    pub state: Option<Json>,
}
pub struct CheckpointRestore { pub status: String, /* 同源仓 */ pub messages: Vec<Message> }

// loop_engine.rs 主循环骨架（保留源仓状态流转注释）
pub enum LoopOutcome { Completed, Suspended, BudgetExhausted, Failed { error: String } }

impl LoopEngine {
    /// run 入口：恢复 checkpoint → run_core（reason→tool→feedback）→ 持久化
    pub async fn run(&self, session: &mut Session, user_input: &str) -> anyhow::Result<LoopOutcome>;
    /// Waiting 态且有新决策 → 消费挂起调用重放续跑；无 → 返回 Suspended
    async fn consume_and_replay(/* ... */) -> /* ... */ { /* ... */ }
}

// provider.rs —— trait 化：生产用 GenaiProvider，测试注入 MockProvider（05 测试清单依赖）
#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// 流式对话；返回 TextDelta / ToolUse / End 事件流
    async fn chat_stream(&self, history: &[Message], tools: &[ToolSpec])
        -> anyhow::Result<Pin<Box<dyn Stream<Item = StreamEvent> + Send>>>;
}

pub struct GenaiProvider { /* genai 客户端 */ }
impl LlmProvider for GenaiProvider { /* ... */ }
```

---

## 调用关系

```
worker/runner(步骤07) ─► LoopEngine::run
                            │
              checkpoint 恢复（agent_runs 表，store.rs）
                            │
        reason ──► provider.chat_stream ──► ToolUse?
                            │                  ├─ ask_user → persist(status=waiting) → Suspended
                            │                  └─ 其他工具 → 执行 → feedback ↺
                            └─ EndTurn → persist(status=completed) → Completed
用户回复 → worker 收到 Resume job → LoopEngine::run(空输入) → consume_and_replay 续跑
```

---

## 设计要点

1. **checkpoint 与消息同事务落库**（domain-extra-rule §3）：persist_step 单事务写消息 + agent_runs 状态，HITL 一致性的根
2. **挂起是一等公民**：waiting 非异常路径，job 正常结束；Resume job 由 gateway 在用户回复后入队
3. **保留源仓 batch/turn 坐标语义**：恢复时不归零、用户输入 start_batch，崩溃恢复测试依赖该语义
4. **裁剪要删净**：被剥离钩子的调用点全部删除，不留注释尸体（coding-rule §7）

---

## 测试清单（src/test/agent/）

- `loop_engine_suspend.rs`：ask_user → waiting checkpoint → 恢复续跑 → completed
- `loop_engine_resume.rs`：Waiting 态带决策重放 / 无决策返回 Suspended
- `loop_engine_crash.rs`：模拟中断 → 重启后从 checkpoint 恢复，budget/坐标不归零
