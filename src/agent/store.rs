//! RunStore：checkpoint 读写（拷贝 fac-ai-rs src/agent/store.rs，落库目标改为本项目八表）
//!
//! checkpoint 与消息同事务落库（domain-extra-rule §3）——HITL 一致性的根。

use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
    TransactionTrait,
};
use serde_json::Value;

use crate::shared::models::agent_run::{self, ActiveModel as RunActive};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::chat_message::{self, ActiveModel as MsgActive, MessageRole};
use crate::shared::schema::chat::{ContentBlock, Message, MessageRole as SchemaRole};

/// 工具执行记录（CheckpointDelta 契约保留；v1 无审计表，不落库）
#[derive(Clone, Debug)]
pub struct ToolExecRecord {
    pub tool_use_id: String,
    pub tool_name: String,
    pub is_error: bool,
    pub created_at: i64,
}

/// checkpoint 增量：本轮产生的消息 + run 状态坐标
#[derive(Clone, Debug)]
pub struct CheckpointDelta {
    /// (消息, batch 覆盖, turn 覆盖)
    pub messages: Vec<(Message, Option<i32>, Option<i32>)>,
    /// 工具执行记录（v1 契约保留，不落表）
    pub tool_executions: Vec<ToolExecRecord>,
    /// running / waiting / completed / failed / budget_exhausted
    pub status: &'static str,
    pub batch: i32,
    pub turn: i32,
    pub total_turns: i32,
    pub cost_cny: f64,
    /// waiting 态挂起 {"suspendedCalls": [...]}
    pub state: Option<Value>,
}

/// checkpoint 恢复数据
#[derive(Clone, Debug)]
pub struct CheckpointRestore {
    pub status: String,
    pub batch: i32,
    pub turn: i32,
    pub total_turns: i32,
    pub cost_cny: f64,
    pub state: Option<Value>,
    /// batch 非空的历史消息（用户答复消息 batch=None，不进 LLM 上下文）
    pub messages: Vec<Message>,
}

impl CheckpointRestore {
    /// 从 state JSON 解析挂起调用清单（waiting 态）
    pub fn suspended_calls(&self) -> Vec<crate::agent::session::SuspendedCall> {
        self.state
            .as_ref()
            .and_then(|s| s.get("suspendedCalls"))
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }
}

/// run 状态读写器（绑定 agent_runs 行）
#[derive(Clone)]
pub struct RunStore {
    db: DatabaseConnection,
    project_id: i64,
    run_id: i64,
    /// 新建 run 标记：load_checkpoint 对新 run 返回 None
    is_new: bool,
}

impl RunStore {
    /// 新建 run 行（status=running，batch=start_batch）并绑定。
    /// ADR-010 启停联动基础：对话消息按项目维度存续，新 run（含问卷提交拉起的
    /// 延续 run）通过 load_checkpoint 继承项目全部 batch 非空历史，对话不断线
    pub async fn new(
        db: &DatabaseConnection,
        project_id: i64,
        start_batch: i32,
    ) -> anyhow::Result<Self> {
        let active = RunActive {
            id: Set(next_id()),
            project_id: Set(project_id),
            status: Set("running".to_string()),
            batch: Set(start_batch),
            turn: Set(0),
            total_turns: Set(0),
            cost_cny: Set(0.0),
            state: Set(None),
            summary: Set(None),
            updated_at: Set(now_millis()),
        };
        let run = active.insert(db).await?;
        // 回填用户消息 run_id：gateway 落库时 run 行尚不存在（run_id=None），
        // run 创建后按 batch 认领同批用户消息（前端轮次分组/锚点依赖该字段）
        chat_message::Entity::update_many()
            .col_expr(chat_message::Column::RunId, Expr::value(run.id))
            .filter(chat_message::Column::ProjectId.eq(project_id))
            .filter(chat_message::Column::Batch.eq(start_batch))
            .filter(chat_message::Column::RunId.is_null())
            .exec(db)
            .await?;
        Ok(Self {
            db: db.clone(),
            project_id,
            run_id: run.id,
            is_new: false,
        })
    }

    /// 绑定既有 run 行（Resume 续跑）
    pub fn bind(db: &DatabaseConnection, project_id: i64, run_id: i64) -> Self {
        Self {
            db: db.clone(),
            project_id,
            run_id,
            is_new: false,
        }
    }

    /// run 行 ID
    pub fn run_id(&self) -> i64 {
        self.run_id
    }

    /// 加载 checkpoint：run 行 + 项目全部 batch 非空消息（新 run 行消息为空时
    /// 返回空历史，restore 正常走 running 分支——Start/延续 run 统一继承项目上下文）
    pub async fn load_checkpoint(&self) -> anyhow::Result<Option<CheckpointRestore>> {
        if self.is_new {
            return Ok(None);
        }
        let run = agent_run::Entity::find_by_id(self.run_id)
            .one(&self.db)
            .await?
            .ok_or_else(|| anyhow::anyhow!("run {} 不存在", self.run_id))?;

        // 管线家族隔离（ADR-021）：batch=0 是原型等系统管线 run 的专属批次，聊天
        // run（batch≥1）不继承 batch=0 消息；batch=0 的迭代 Resume 也只继承 batch=0
        // 历史——两条管线上下文互不渗透
        let family = if run.batch == 0 {
            chat_message::Column::Batch.eq(0)
        } else {
            chat_message::Column::Batch.gt(0)
        };
        let rows = chat_message::Entity::find()
            .filter(chat_message::Column::ProjectId.eq(self.project_id))
            .filter(chat_message::Column::Batch.is_not_null())
            .filter(family)
            .order_by_asc(chat_message::Column::Batch)
            .order_by_asc(chat_message::Column::CreatedAt)
            .order_by_asc(chat_message::Column::Id)
            .all(&self.db)
            .await?;

        let mut messages: Vec<Message> = rows
            .into_iter()
            .map(|row| {
                let content: Vec<ContentBlock> =
                    serde_json::from_value(row.content.clone()).unwrap_or_default();
                // 用户消息文本注入 [msg:id] 前缀（仅 LLM 上下文可见，DB/前端零影响）：
                // requirement_write 溯源 kind=message 需要引用消息 id，而 checkpoint
                // 历史是模型获知 id 的唯一通道（gateway 落库内容保持干净）
                let content = if matches!(row.role, MessageRole::User) {
                    prefix_user_msg(row.id, content)
                } else {
                    content
                };
                Message {
                    role: role_from_entity(&row.role),
                    content,
                    batch: row.batch,
                    turn: row.turn,
                }
            })
            .collect();
        // 防御：跳过首条 system 消息（system prompt 不持久化，运行时注入）
        if messages
            .first()
            .is_some_and(|m| m.role == SchemaRole::System)
        {
            messages.remove(0);
        }
        // 防御：修复历史损伤的 tool 配对序列（DeepSeek/OpenAI 全量校验 call_id 配对）
        let messages = repair_tool_pairing(messages);
        // 防御："忽略续跑 → 自动重挂起 → 补答"会产生同 call_id 的多条结果行，
        // 收敛为"最新内容落在首次出现的位置"（紧随其 assistant tool_calls 消息，
        // 满足上游配对校验），重复行剔除
        let messages = dedupe_tool_results(messages);

        Ok(Some(CheckpointRestore {
            status: run.status,
            batch: run.batch,
            turn: run.turn,
            total_turns: run.total_turns,
            cost_cny: run.cost_cny,
            state: run.state,
            messages,
        }))
    }
    /// checkpoint 单事务写：消息 + agent_runs 状态（HITL 一致性根）。
    /// 返回按 delta.messages 顺序落库的消息 id 列表（题卡 NOTIFY 按消息 id 定位用）
    pub async fn checkpoint(&self, delta: &CheckpointDelta) -> anyhow::Result<Vec<i64>> {
        let tx = self.db.begin().await?;
        let now = now_millis();
        let mut ids = Vec::with_capacity(delta.messages.len());

        for (msg, batch, turn) in &delta.messages {
            let id = next_id();
            let active = MsgActive {
                id: Set(id),
                project_id: Set(self.project_id),
                role: Set(role_to_entity(&msg.role)),
                content: Set(serde_json::to_value(&msg.content)?),
                run_id: Set(Some(self.run_id)),
                batch: Set(msg.batch.or(*batch)),
                turn: Set(msg.turn.or(*turn)),
                created_at: Set(now),
            };
            active.insert(&tx).await?;
            ids.push(id);
        }

        let update = RunActive {
            id: Set(self.run_id),
            project_id: Set(self.project_id),
            status: Set(delta.status.to_string()),
            batch: Set(delta.batch),
            turn: Set(delta.turn),
            total_turns: Set(delta.total_turns),
            cost_cny: Set(delta.cost_cny),
            state: Set(delta.state.clone()),
            summary: Set(None),
            updated_at: Set(now),
        };
        update.update(&tx).await?;

        tx.commit().await?;
        Ok(ids)
    }
}

/// 实体角色 → schema 角色
fn role_from_entity(role: &MessageRole) -> SchemaRole {
    match role {
        MessageRole::User => SchemaRole::User,
        MessageRole::Assistant => SchemaRole::Assistant,
        MessageRole::System => SchemaRole::System,
        MessageRole::Tool => SchemaRole::Tool,
    }
}

/// schema 角色 → 实体角色
fn role_to_entity(role: &SchemaRole) -> MessageRole {
    match role {
        SchemaRole::User => MessageRole::User,
        SchemaRole::Assistant => MessageRole::Assistant,
        SchemaRole::System => MessageRole::System,
        SchemaRole::Tool => MessageRole::Tool,
    }
}

/// 用户消息文本块注入 `[msg:{id}] ` 前缀（仅文本块，工具/推理块不动）。
/// 前缀是模型引用对话原话（requirement_write 溯源 kind=message）的唯一 id 来源；
/// 注入发生在 checkpoint 加载时而非落库时，DB 行与前端展示保持干净，
/// 且每次加载幂等重注入，不随 checkpoint 持久化而累积。
fn prefix_user_msg(msg_id: i64, content: Vec<ContentBlock>) -> Vec<ContentBlock> {
    content
        .into_iter()
        .map(|b| match b {
            ContentBlock::Text { text } => ContentBlock::Text {
                text: format!("[msg:{msg_id}] {text}"),
            },
            other => other,
        })
        .collect()
}

/// 修复历史损伤的 tool 配对序列（全量重放前的防御）。
/// DeepSeek/OpenAI 校验 assistant.tool_calls 的每个 call_id 必须有紧随的 tool
/// 响应；历史遗留的损伤轮（如旧版挂起路径丢弃同轮已完成结果）会随 checkpoint
/// 全量重放，导致后续所有 Resume 请求 400（insufficient tool messages）。
/// 线性扫描：记录未应答 call_id；一旦出现非 tool 消息（user/assistant）且仍有
/// 未应答 id——这些 id 已永远无法被应答——在其前插入合成 tool 结果补齐配对。
/// 末尾仍开放的 call_id 不处理：那是本轮挂起调用，由 consume_and_replay 注入。
pub(crate) fn repair_tool_pairing(messages: Vec<Message>) -> Vec<Message> {
    use std::collections::HashSet;

    let mut out: Vec<Message> = Vec::with_capacity(messages.len());
    let mut unanswered: Vec<String> = Vec::new();
    let mut answered: HashSet<String> = HashSet::new();

    for m in messages {
        if m.role == SchemaRole::Tool {
            for b in &m.content {
                if let ContentBlock::ToolResult { tool_use_id, .. } = b {
                    answered.insert(tool_use_id.clone());
                }
            }
            unanswered.retain(|id| !answered.contains(id));
            out.push(m);
            continue;
        }
        // 非 tool 消息封死了补答窗口：先补齐仍未应答的 call_id
        if !unanswered.is_empty() {
            let blocks: Vec<ContentBlock> = unanswered
                .drain(..)
                .map(|id| ContentBlock::tool_result_ok(id, "（工具结果因历史数据损坏缺失）"))
                .collect();
            out.push(Message {
                role: SchemaRole::Tool,
                content: blocks,
                batch: None,
                turn: None,
            });
        }
        if m.role == SchemaRole::Assistant {
            for b in &m.content {
                if let ContentBlock::ToolUse { id, .. } = b {
                    unanswered.push(id.clone());
                }
            }
        }
        out.push(m);
    }
    out
}

/// 同 call_id 的 tool_result 去重收敛："忽略续跑 → 自动重挂起 → 补答"链路会
/// 为同一调用先后落两条结果行（忽略占位 + 最新答案）。收敛规则：最新内容覆盖，
/// 保留首次出现的位置（紧随其 assistant tool_calls 消息，满足上游配对校验），
/// 重复行剔除；全部块被剔除的空 tool 消息整体丢弃。
pub(crate) fn dedupe_tool_results(messages: Vec<Message>) -> Vec<Message> {
    use std::collections::{HashMap, HashSet};

    // 顺序扫描取每 call_id 最新内容（补答行落库更晚，天然覆盖占位行）
    let mut latest: HashMap<String, String> = HashMap::new();
    for m in &messages {
        for b in &m.content {
            if let ContentBlock::ToolResult {
                tool_use_id,
                content,
                ..
            } = b
            {
                latest.insert(tool_use_id.clone(), content.clone());
            }
        }
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<Message> = Vec::with_capacity(messages.len());
    for m in messages {
        let mut blocks = Vec::with_capacity(m.content.len());
        for mut b in m.content {
            let keep = match &b {
                ContentBlock::ToolResult { tool_use_id, .. } => seen.insert(tool_use_id.clone()),
                _ => true,
            };
            if !keep {
                continue;
            }
            // 首次出现的位置就地写入最新内容
            if let ContentBlock::ToolResult {
                tool_use_id,
                content,
                ..
            } = &mut b
                && let Some(newest) = latest.get(tool_use_id)
            {
                *content = newest.clone();
            }
            blocks.push(b);
        }
        if !blocks.is_empty() {
            out.push(Message {
                role: m.role,
                content: blocks,
                batch: m.batch,
                turn: m.turn,
            });
        }
    }
    out
}
