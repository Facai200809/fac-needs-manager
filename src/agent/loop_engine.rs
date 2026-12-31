//! LoopEngine：恢复 checkpoint → reason→tool→feedback 循环 → 挂起/终止 → 持久化
//!
//! 拷贝裁剪自 fac-ai-rs src/agent/loop_engine.rs（剥离 hooks/skills/MCP/memory/
//! compaction/取消令牌），保留 batch/turn 坐标与 HITL 挂起恢复语义。
//!
//! 坐标语义（与 gateway/store 约定）：
//! - 用户输入消息：batch = run 批次号，turn = None（gateway 落库，LoopEngine 只入历史不落库）
//! - assistant / tool 消息：batch = run 批次号，turn = 当前轮次（checkpoint 落库）
//! - 用户答复消息（Resume 触发）：batch = None（checkpoint 恢复不加载，避免
//!   tool_use→user→tool 序列被 LLM 拒绝；决策经 Resume payload → consume_and_replay 注入）

use std::sync::Arc;

use futures::StreamExt;
use serde_json::json;

use crate::agent::provider::{LlmProvider, StreamEvent};
use crate::agent::session::{Session, SuspendedCall};
use crate::agent::store::{CheckpointDelta, RunStore, ToolExecRecord};
use crate::agent::tools::{ToolContext, ToolRegistry};
use crate::shared::schema::chat::{ContentBlock, Message, ToolCall};

/// 循环结束结果
#[derive(Clone, Debug)]
pub enum LoopOutcome {
    /// 自然收口：模型不再调用工具
    Completed { text: String },
    /// HITL 挂起：waiting checkpoint 已落库，等待用户决策
    Suspended {
        text: String,
        suspended_calls: Vec<SuspendedCall>,
    },
    /// 预算耗尽（轮次或成本）
    BudgetExhausted {
        turns: u32,
        cost_cny: f64,
        partial: String,
    },
    /// 运行失败
    Failed { error: String },
}

/// 用户决策（Resume payload → LoopEngine 注入）
#[derive(Clone, Debug)]
pub struct Decision {
    pub tool_use_id: String,
    /// None = 用户跳过该问题
    pub value: Option<String>,
}

/// 待落库消息（本轮产生，随 checkpoint 落库后清空）
type PendingMsg = (Message, Option<i32>, Option<i32>);

/// 增量回调类型：(kind, text)，kind = "text" | "reasoning"
type TextSink = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// 工具调用即时回调类型（参数：工具名）
type ToolSink = Arc<dyn Fn(&str) + Send + Sync>;

/// tool-calling 主循环
pub struct LoopEngine {
    provider: Arc<dyn LlmProvider>,
    registry: ToolRegistry,
    store: Option<RunStore>,
    /// 工具库句柄（基线体系工具需要；runner 组装注入，纯内存测试可不注入）
    db: Option<sea_orm::DatabaseConnection>,
    /// LLM 解析器（baseline_seal 工具内联审计用；runner 注入，纯内存测试可不注入）
    llm: Option<Arc<crate::agent::provider::LlmResolver>>,
    /// 构建配置（prototype_build 工具用；runner 组装注入，纯内存测试可不注入）
    prototype_build: Option<crate::agent::prototype_support::PrototypeBuildCfg>,
    /// 文本增量回调（SSE 节流通知由调用方实现）
    text_sink: Option<TextSink>,
    /// 工具调用即时回调（工具开跑即通知，不等回合落库）
    tool_sink: Option<ToolSink>,
    /// Resume 场景的用户决策
    pending_decisions: Vec<Decision>,
    /// "忽略续跑"用户输入（waiting 态纯文本，ADR-009 后契约）：挂起问题不作答，
    /// 输入以"暂时忽略 + 新输入"构造注入 tool_result；batch 收口后由 runner
    /// 判定是否自动重回挂起态
    deferred_input: Option<String>,
}

impl LoopEngine {
    /// 构造循环引擎
    pub fn new(
        provider: Arc<dyn LlmProvider>,
        registry: ToolRegistry,
        store: Option<RunStore>,
    ) -> Self {
        Self {
            provider,
            registry,
            store,
            db: None,
            llm: None,
            prototype_build: None,
            text_sink: None,
            tool_sink: None,
            pending_decisions: Vec::new(),
            deferred_input: None,
        }
    }

    /// 注入工具库句柄（ToolContext.db 唯一来源，工具内禁止自建连接）
    pub fn with_db(mut self, db: sea_orm::DatabaseConnection) -> Self {
        self.db = Some(db);
        self
    }

    /// 注入 LLM 解析器（ToolContext.llm 唯一来源，工具内联审计用）
    pub fn with_llm(mut self, llm: Arc<crate::agent::provider::LlmResolver>) -> Self {
        self.llm = Some(llm);
        self
    }

    /// 注入构建配置（ToolContext.prototype_build 唯一来源，prototype_build 工具用）
    pub fn with_prototype_build(
        mut self,
        cfg: crate::agent::prototype_support::PrototypeBuildCfg,
    ) -> Self {
        self.prototype_build = Some(cfg);
        self
    }

    /// 注入文本增量回调
    pub fn with_text_sink(mut self, sink: TextSink) -> Self {
        self.text_sink = Some(sink);
        self
    }

    /// 注入工具调用即时回调
    pub fn with_tool_sink(mut self, sink: ToolSink) -> Self {
        self.tool_sink = Some(sink);
        self
    }

    /// 注入用户决策（Resume）
    pub fn with_decisions(mut self, decisions: Vec<Decision>) -> Self {
        self.pending_decisions = decisions;
        self
    }

    /// 注入"忽略续跑"用户输入（waiting 态纯文本）
    pub fn with_deferred_input(mut self, input: Option<String>) -> Self {
        self.deferred_input = input;
        self
    }

    /// run 入口：恢复 checkpoint → （Waiting 有决策则重放续跑）→ seed 用户输入 → 主循环
    pub async fn run(
        &self,
        session: &mut Session,
        user_input: &str,
    ) -> anyhow::Result<LoopOutcome> {
        // 1. checkpoint 恢复（新 run 时 store.load_checkpoint 返回 None）
        if session.restored.is_none()
            && let Some(store) = &self.store
            && let Some(restore) = store.load_checkpoint().await?
        {
            session.restored = Some(restore);
        }
        let mut pending: Vec<PendingMsg> = Vec::new();

        if let Some(restore) = session.restored.clone() {
            // 坐标与预算不归零（崩溃恢复语义）
            session.start_batch = restore.batch;
            session.budget.turns_used = restore.turn.max(0) as u32;
            session.budget.cost_used = restore.cost_cny;
            session.suspended_calls = restore.suspended_calls();
            session.history = crate::shared::schema::chat::ConversationHistory::from_messages(
                restore.messages.clone(),
            );

            match restore.status.as_str() {
                // Waiting 态 + 有决策 → 消费挂起调用重放续跑
                "waiting" => {
                    if self.pending_decisions.is_empty() {
                        session.run_status = crate::agent::session::RunStatus::Waiting;
                        return Ok(LoopOutcome::Suspended {
                            text: String::new(),
                            suspended_calls: session.suspended_calls.clone(),
                        });
                    }
                    self.consume_and_replay(session, &mut pending);
                }
                // 已收口的 run 不再续跑
                "completed" => {
                    session.run_status = crate::agent::session::RunStatus::Done;
                    return Ok(LoopOutcome::Completed {
                        text: String::new(),
                    });
                }
                _ => {
                    session.run_status = crate::agent::session::RunStatus::Running;
                }
            }
        }

        // 2. system prompt 注入（不落库；checkpoint 恢复时防御性剔除首条 system）
        let has_system = session
            .history
            .iter()
            .any(|m| m.role == crate::shared::schema::chat::MessageRole::System);
        if !has_system {
            session
                .history
                .push(Message::system(session.config.system_prompt.clone()));
        }

        // 3. seed 用户输入：按 batch 判定避免重复 seed（gateway 已落库同 batch 消息）
        if !user_input.is_empty() {
            let already_seeded = session.history.iter().any(|m| {
                m.role == crate::shared::schema::chat::MessageRole::User
                    && m.batch == Some(session.start_batch)
            });
            if !already_seeded {
                session.history.push(
                    Message::user(user_input.to_string())
                        .with_coord(Some(session.start_batch), None),
                );
            }
        }

        // 4. 主循环
        self.run_inner(session, &mut pending).await
    }

    /// Waiting 态消费挂起调用：决策答案作为工具结果重放进历史。
    ///
    /// 三种通道：
    /// - 常规：tool_result 注入答案 / skip 语义
    /// - defer（deferred_input 非空，用户文本续跑）：问题不作答，tool_result 注入
    ///   "暂时忽略本轮提问 + 新输入"构造（问卷轮保持 collecting 不动）
    /// - 补答（call 在历史中已有 tool_result，即自动重挂起后的续答）：内存中原地
    ///   覆盖既有结果内容为最新答案，新结果行仅进 pending 落库、不进 history——
    ///   checkpoint 重载经 dedupe_tool_results 收敛为"最新内容落原位"，避免
    ///   重复 call_id 的 tool 消息触发上游配对校验失败
    fn consume_and_replay(&self, session: &mut Session, pending: &mut Vec<PendingMsg>) {
        let turn = session.budget.turns_used as i32;
        let mut blocks = Vec::new();
        for sc in &session.suspended_calls {
            let value = self
                .pending_decisions
                .iter()
                .find(|d| d.tool_use_id == sc.tool_use_id)
                .and_then(|d| d.value.clone());
            let answer = match value {
                Some(v) if !v.is_empty() => v,
                _ => "（用户未回答此问题，已跳过）".to_string(),
            };

            // 补答通道：历史已有该调用的结果（defer 注入的"忽略"占位）
            if let Some((mi, bi)) = find_tool_result(&session.history, &sc.tool_use_id) {
                if let Some(ContentBlock::ToolResult { content, .. }) =
                    session.history.messages[mi].content.get_mut(bi)
                {
                    *content = answer.clone();
                }
                let msg = Message {
                    role: crate::shared::schema::chat::MessageRole::Tool,
                    content: vec![ContentBlock::tool_result_ok(sc.tool_use_id.clone(), answer)],
                    batch: Some(session.start_batch),
                    turn: Some(turn),
                };
                pending.push((msg, Some(session.start_batch), Some(turn)));
                continue;
            }

            let content = match &self.deferred_input {
                Some(input) => {
                    format!("用户暂时忽略了本轮提问（未作答），并发来了新的输入：{input}")
                }
                None => answer,
            };
            blocks.push(ContentBlock::tool_result_ok(
                sc.tool_use_id.clone(),
                content,
            ));
        }

        if !blocks.is_empty() {
            let msg = Message {
                role: crate::shared::schema::chat::MessageRole::Tool,
                content: blocks,
                batch: Some(session.start_batch),
                turn: Some(turn),
            };
            pending.push((msg.clone(), Some(session.start_batch), Some(turn)));
            session.history.push(msg);
        }

        session.suspended_calls.clear();
        session.run_status = crate::agent::session::RunStatus::Running;
    }

    /// reason → tool → feedback 主循环（工具串行分发）
    async fn run_inner(
        &self,
        session: &mut Session,
        pending: &mut Vec<PendingMsg>,
    ) -> anyhow::Result<LoopOutcome> {
        loop {
            // 预算检查（轮次 / 成本）
            if session.budget.turns_used >= session.budget.max_turns
                || session.budget.cost_used >= session.budget.max_cost_cny
            {
                self.persist(
                    session,
                    pending,
                    "budget_exhausted",
                    suspended_state(&session.suspended_calls),
                )
                .await?;
                return Ok(LoopOutcome::BudgetExhausted {
                    turns: session.budget.turns_used,
                    cost_cny: session.budget.cost_used,
                    partial: last_assistant_text(session),
                });
            }

            // ── reason：流式推理 ──
            let tools = self.registry.specs();
            let mut stream = self.provider.chat_stream(&session.history, &tools).await?;
            let mut text = String::new();
            let mut reasoning = String::new();
            let mut tool_calls: Vec<ToolCall> = Vec::new();
            let mut stop_reason = String::new();
            let mut prompt_tokens = 0i64;
            let mut completion_tokens = 0i64;

            while let Some(ev) = stream.next().await {
                match ev {
                    StreamEvent::TextDelta(d) => {
                        text.push_str(&d);
                        if let Some(sink) = &self.text_sink {
                            sink("text", &d);
                        }
                    }
                    StreamEvent::ReasoningDelta(d) => {
                        reasoning.push_str(&d);
                        if let Some(sink) = &self.text_sink {
                            sink("reasoning", &d);
                        }
                    }
                    StreamEvent::ToolUse(tc) => {
                        // 工具开跑即通知（前端"思考与执行过程"实时补充工具步骤）
                        if let Some(sink) = &self.tool_sink {
                            sink(&tc.name);
                        }
                        tool_calls.push(tc);
                    }
                    StreamEvent::End {
                        stop_reason: sr,
                        prompt_tokens: p,
                        completion_tokens: c,
                    } => {
                        stop_reason = sr;
                        prompt_tokens = p;
                        completion_tokens = c;
                    }
                    // 流中断（429/网络断开等）：先落库 pending（首轮流错误时用户消息在此，
                    // 不落库刷新即丢），再返回 Failed，runner 负责事件送达
                    StreamEvent::Failed(e) => {
                        self.persist(session, pending, "failed", None).await?;
                        return Ok(LoopOutcome::Failed { error: e });
                    }
                }
            }

            session.budget.turns_used += 1;
            session.budget.cost_used += estimate_cost_cny(prompt_tokens, completion_tokens);
            let turn = session.budget.turns_used as i32;

            // assistant 消息（reasoning + text + tool_use 块）
            let mut blocks = Vec::new();
            if !reasoning.is_empty() {
                blocks.push(ContentBlock::Reasoning { reasoning });
            }
            if !text.is_empty() {
                blocks.push(ContentBlock::text(text.clone()));
            }
            for tc in &tool_calls {
                blocks.push(ContentBlock::tool_use(
                    tc.id.clone(),
                    tc.name.clone(),
                    tc.args.clone(),
                ));
            }
            if !blocks.is_empty() {
                let msg = Message {
                    role: crate::shared::schema::chat::MessageRole::Assistant,
                    content: blocks,
                    batch: Some(session.start_batch),
                    turn: Some(turn),
                };
                session.history.push(msg.clone());
                pending.push((msg, Some(session.start_batch), Some(turn)));
            }

            // ── 无工具调用：自然收口 ──
            if tool_calls.is_empty() {
                self.persist(session, pending, "completed", None).await?;
                session.run_status = crate::agent::session::RunStatus::Done;
                return Ok(LoopOutcome::Completed { text });
            }

            // ── 工具分发（串行） ──
            let mut result_blocks = Vec::new();
            let mut suspended: Vec<SuspendedCall> = Vec::new();
            let mut records = Vec::new();
            for tc in &tool_calls {
                let result = self.dispatch_tool(session, tc).await;
                if result.suspended {
                    suspended.push(SuspendedCall {
                        tool_use_id: tc.id.clone(),
                        tool_name: tc.name.clone(),
                        args: tc.args.clone(),
                    });
                }
                records.push(ToolExecRecord {
                    tool_use_id: tc.id.clone(),
                    tool_name: tc.name.clone(),
                    is_error: result.is_error,
                    created_at: crate::shared::models::base::now_millis(),
                });
                result_blocks.push(if result.is_error {
                    ContentBlock::tool_result_error(tc.id.clone(), result.content)
                } else {
                    ContentBlock::tool_result_ok(tc.id.clone(), result.content)
                });
            }

            // 挂起路径：assistant 消息已落；同轮"已完成"工具的结果必须一并落库——
            // DeepSeek/OpenAI 校验 assistant.tool_calls 的每个 call_id 都要有紧随的
            // tool 响应，丢弃已完成结果会导致 Resume 请求 400
            // （insufficient tool messages following tool_calls）。挂起部分的占位
            // 结果剔除，仍由 Resume 时 consume_and_replay 注入（避免重复 tool_result）
            if !suspended.is_empty() {
                session.suspended_calls = suspended.clone();
                session.run_status = crate::agent::session::RunStatus::Waiting;
                let suspended_ids: std::collections::HashSet<&str> =
                    suspended.iter().map(|s| s.tool_use_id.as_str()).collect();
                let done_blocks: Vec<_> = result_blocks
                    .into_iter()
                    .filter(|b| match b {
                        ContentBlock::ToolResult { tool_use_id, .. } => {
                            !suspended_ids.contains(tool_use_id.as_str())
                        }
                        _ => true,
                    })
                    .collect();
                if !done_blocks.is_empty() {
                    let done = Message {
                        role: crate::shared::schema::chat::MessageRole::Tool,
                        content: done_blocks,
                        batch: Some(session.start_batch),
                        turn: Some(turn),
                    };
                    session.history.push(done.clone());
                    pending.push((done, Some(session.start_batch), Some(turn)));
                }
                self.persist(
                    session,
                    pending,
                    "waiting",
                    Some(json!({ "suspendedCalls": suspended })),
                )
                .await?;
                return Ok(LoopOutcome::Suspended {
                    text,
                    suspended_calls: session.suspended_calls.clone(),
                });
            }

            // 工具结果消息（正常执行）
            let msg = Message {
                role: crate::shared::schema::chat::MessageRole::Tool,
                content: result_blocks,
                batch: Some(session.start_batch),
                turn: Some(turn),
            };
            session.history.push(msg.clone());
            pending.push((msg, Some(session.start_batch), Some(turn)));

            // 每轮 running step 落库（含本轮消息，落库后清空 pending 防重复）
            self.persist(session, pending, "running", None).await?;
            pending.clear();
            let _ = stop_reason; // stop_reason v1 仅日志用途
        }
    }

    /// 按注册表分发工具；未知工具返回错误结果
    async fn dispatch_tool(
        &self,
        session: &Session,
        tc: &ToolCall,
    ) -> crate::agent::tools::ToolResult {
        let Some(tool) = self.registry.get(&tc.name) else {
            return crate::agent::tools::ToolResult::error(format!("未知工具: {}", tc.name));
        };
        let ctx = ToolContext {
            session_id: session.id.clone(),
            project_id: session.project_id,
            workspace: session.workspace.clone(),
            batch: session.start_batch.max(0) as usize,
            turn: session.budget.turns_used as usize,
            db: self.db.clone(),
            run_id: self.store.as_ref().map(|s| s.run_id()),
            llm: self.llm.clone(),
            prototype_build: self.prototype_build.clone(),
        };
        let result = tool.call(tc.args.clone(), &ctx).await;
        if result.is_error {
            tracing::warn!(tool = %tc.name, "工具执行失败: {}", result.content);
        }
        result
    }

    /// checkpoint 持久化（消息 + run 状态同事务）；
    /// 题卡 tool_result 消息落库后：回填卡行 message_id + 发 EV_QUESTION_CARDS_CHANGED
    /// 信号 NOTIFY（ADR-018 决策 5 单通道修订：无 payload，客户端收到后重拉
    /// GET interview/questions；信号允许丢，SSE 重连 onopen 重拉兜底）
    async fn persist(
        &self,
        session: &Session,
        pending: &[PendingMsg],
        status: &'static str,
        state: Option<serde_json::Value>,
    ) -> anyhow::Result<()> {
        if let Some(store) = &self.store {
            let delta = CheckpointDelta {
                messages: pending.to_vec(),
                tool_executions: Vec::new(),
                status,
                batch: session.start_batch,
                turn: session.budget.turns_used as i32,
                total_turns: session.budget.max_turns as i32,
                cost_cny: session.budget.cost_used,
                state,
            };
            let ids = store.checkpoint(&delta).await?;
            if self.db.is_some() {
                for (i, (msg, _, _)) in delta.messages.iter().enumerate() {
                    let card = if msg.role == crate::shared::schema::chat::MessageRole::Tool {
                        msg.content.iter().find_map(|b| match b {
                            ContentBlock::ToolResult {
                                content,
                                is_error: false,
                                ..
                            } => crate::shared::interview_domain::parse_card_text(content),
                            _ => None,
                        })
                    } else {
                        None
                    };
                    if let (Some(card), Some(db), Some(&id)) = (card, self.db.as_ref(), ids.get(i))
                    {
                        // 回填卡行 message_id（失败仅告警：卡已在表，历史分页兜底）
                        if card.id > 0
                            && let Err(e) = sea_orm::ActiveModelTrait::update(
                                crate::shared::models::interview_question_card::ActiveModel {
                                    id: sea_orm::Set(card.id),
                                    message_id: sea_orm::Set(Some(id)),
                                    ..Default::default()
                                },
                                db,
                            )
                            .await
                        {
                            tracing::warn!(card_id = card.id, error = %e, "题卡行 message_id 回填失败");
                        }
                        crate::shared::events::notify_event(
                            db,
                            &crate::shared::events::RunEvent {
                                project_id: session.project_id,
                                kind: crate::shared::events::EV_QUESTION_CARDS_CHANGED.to_string(),
                                payload: serde_json::json!({}),
                            },
                        )
                        .await?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// waiting 态 state JSON（v1 无挂起时保留原 state）
fn suspended_state(suspended_calls: &[SuspendedCall]) -> Option<serde_json::Value> {
    if suspended_calls.is_empty() {
        None
    } else {
        Some(json!({ "suspendedCalls": suspended_calls }))
    }
}

/// 定位历史中某 tool_use_id 的既有 tool_result 块（消息下标, 块下标）
fn find_tool_result(
    history: &crate::shared::schema::chat::ConversationHistory,
    tool_use_id: &str,
) -> Option<(usize, usize)> {
    history.messages.iter().enumerate().find_map(|(mi, m)| {
        m.content.iter().enumerate().find_map(|(bi, b)| {
            matches!(b, ContentBlock::ToolResult { tool_use_id: id, .. } if id == tool_use_id)
                .then_some((mi, bi))
        })
    })
}

/// 最后一条 assistant 消息文本（预算耗尽的 partial 输出）
fn last_assistant_text(session: &Session) -> String {
    session
        .history
        .messages
        .iter()
        .rev()
        .find(|m| m.role == crate::shared::schema::chat::MessageRole::Assistant)
        .map(|m| m.text())
        .unwrap_or_default()
}

/// token 用量 → 成本估算（CNY，粗粒度：输入 3 元/百万 token、输出 15 元/百万 token）
fn estimate_cost_cny(prompt_tokens: i64, completion_tokens: i64) -> f64 {
    prompt_tokens.max(0) as f64 * 3.0 / 1_000_000.0
        + completion_tokens.max(0) as f64 * 15.0 / 1_000_000.0
}
