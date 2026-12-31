//! LLM 流式调用封装（genai）
//!
//! trait 化：生产用 GenaiProvider，测试注入 MockProvider（见 src/test/common）。

use std::pin::Pin;
use std::sync::Arc;

use futures::stream::{Stream, StreamExt};
use genai::adapter::AdapterKind;
use genai::chat::{
    ChatMessage as GenaiChatMessage, ChatOptions, ChatRequest, ChatStreamEvent, ContentPart,
    MessageContent, StopReason as GenaiStopReason, Tool as GenaiTool, ToolCall as GenaiToolCall,
    ToolResponse as GenaiToolResponse,
};
use genai::resolver::{AuthData, AuthResolver, Endpoint};
use genai::{Client, ModelIden, ServiceTarget};

use crate::agent::tools::ToolSpec;
/// genai 流事件封装所需的公共构造；适配器枚举来自 API 契约（schema::api::LlmAdapter）
use crate::shared::schema::api::LlmAdapter;
use crate::shared::schema::chat::{
    ContentBlock, ConversationHistory, Message, MessageRole, ToolCall,
};

/// 流式事件（provider → LoopEngine）
#[derive(Clone, Debug)]
pub enum StreamEvent {
    TextDelta(String),
    ReasoningDelta(String),
    /// 工具调用（流末从 captured_tool_calls 发出）
    ToolUse(ToolCall),
    End {
        stop_reason: String,
        prompt_tokens: i64,
        completion_tokens: i64,
    },
    /// 流中断（网络断开 / 429 配额 / 5xx 等）：LoopEngine 收到即终止本轮并落 Failed
    Failed(String),
}

/// LLM Provider 抽象
#[async_trait::async_trait]
pub trait LlmProvider: Send + Sync {
    /// 流式对话；返回事件流（以 End 事件收尾）
    async fn chat_stream(
        &self,
        history: &ConversationHistory,
        tools: &[ToolSpec],
    ) -> anyhow::Result<Pin<Box<dyn Stream<Item = StreamEvent> + Send>>>;
}

/// 基于 genai 的生产实现
pub struct GenaiProvider {
    client: Client,
    model: String,
}

/// API 契约适配器枚举 → genai AdapterKind（预设一一对应，未知即契约/库版本漂移）
fn adapter_kind_of(adapter: LlmAdapter) -> anyhow::Result<AdapterKind> {
    AdapterKind::from_lower_str(adapter.as_lower_str())
        .ok_or_else(|| anyhow::anyhow!("genai 未支持适配器 {}", adapter.as_lower_str()))
}

/// 归一化 base_url：确保结尾有 `/`（genai 用 Url::join 追加操作路径，缺斜杠会吞掉末段）
fn normalize_base_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.ends_with('/') {
        trimmed.to_string()
    } else {
        format!("{trimmed}/")
    }
}

impl GenaiProvider {
    /// 从适配器枚举构造。
    ///
    /// base_url 非空：ServiceTarget 覆盖 endpoint（通用协议适配器 / 自定义网关）。
    /// base_url 为空：走 genai 各预设的默认 endpoint（含 zai coding 的
    /// `zai_coding::` 命名空间路由），auth 经 AuthResolver 注入库内 key。
    pub fn new(
        provider: LlmAdapter,
        base_url: &str,
        api_key: &str,
        model: &str,
    ) -> anyhow::Result<Self> {
        let adapter_kind = adapter_kind_of(provider)?;
        let client = if base_url.trim().is_empty() {
            let key = api_key.to_string();
            Client::builder()
                .with_adapter_kind(adapter_kind)
                .with_auth_resolver(AuthResolver::from_resolver_fn(move |_model: ModelIden| {
                    Ok(Some(AuthData::from_single(key.clone())))
                }))
                .build()
        } else {
            let target = ServiceTarget {
                endpoint: Endpoint::from_owned(normalize_base_url(base_url)),
                auth: AuthData::from_single(api_key.to_string()),
                model: ModelIden::new(adapter_kind, model.to_string()),
            };
            Client::builder()
                .with_adapter_kind(adapter_kind)
                .with_service_target_resolver_fn(move |_inferred| Ok(target.clone()))
                .build()
        };
        Ok(Self {
            client,
            model: model.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl LlmProvider for GenaiProvider {
    async fn chat_stream(
        &self,
        history: &ConversationHistory,
        tools: &[ToolSpec],
    ) -> anyhow::Result<Pin<Box<dyn Stream<Item = StreamEvent> + Send>>> {
        let chat_req = convert_history_to_genai(history, tools);
        // capture 全开：流结束后聚合完整文本/工具调用/用量（capture_tool_calls 必开，
        // 否则 captured_tool_calls() 为空导致工具从未执行）
        let opts = ChatOptions::default()
            .with_capture_usage(true)
            .with_capture_content(true)
            .with_capture_tool_calls(true)
            .with_capture_reasoning_content(true);

        let resp = self
            .client
            .exec_chat_stream(&self.model, chat_req, Some(&opts))
            .await?;

        Ok(Box::pin(futures::stream::unfold(
            GenaiStreamState {
                stream: resp.stream,
                pending: std::collections::VecDeque::new(),
                done: false,
            },
            |mut st| async move {
                loop {
                    if let Some(ev) = st.pending.pop_front() {
                        return Some((ev, st));
                    }
                    if st.done {
                        // None 结束事件流
                        return None;
                    }
                    match st.stream.next().await {
                        Some(Ok(ChatStreamEvent::End(end))) => {
                            st.done = true;
                            let stop_reason = map_stop_reason(end.captured_stop_reason.as_ref());
                            let prompt_tokens = end
                                .captured_usage
                                .as_ref()
                                .and_then(|u| u.prompt_tokens)
                                .unwrap_or(0)
                                .max(0) as i64;
                            let completion_tokens = end
                                .captured_usage
                                .as_ref()
                                .and_then(|u| u.completion_tokens)
                                .unwrap_or(0)
                                .max(0) as i64;
                            st.pending.push_back(StreamEvent::End {
                                stop_reason,
                                prompt_tokens,
                                completion_tokens,
                            });
                            if let Some(tcs) = end.captured_tool_calls() {
                                for tc in tcs {
                                    st.pending.push_back(StreamEvent::ToolUse(ToolCall {
                                        id: tc.call_id.clone(),
                                        name: tc.fn_name.clone(),
                                        args: tc.fn_arguments.clone(),
                                    }));
                                }
                            }
                        }
                        // 工具参数增量块跳过：完整调用统一从 End 的 captured_tool_calls 发出
                        Some(Ok(ChatStreamEvent::ToolCallChunk(_))) => {}
                        Some(Ok(ChatStreamEvent::Chunk(chunk))) => {
                            return Some((StreamEvent::TextDelta(chunk.content), st));
                        }
                        Some(Ok(ChatStreamEvent::ReasoningChunk(chunk))) => {
                            return Some((StreamEvent::ReasoningDelta(chunk.content), st));
                        }
                        Some(Ok(_)) => {}
                        Some(Err(e)) => {
                            // 错误不再静默吞掉：显式 Failed 事件向上传播（LoopEngine → runner → SSE）
                            let msg = e.to_string();
                            tracing::warn!(error = %msg, "LLM 流式响应出错");
                            return Some((StreamEvent::Failed(msg), st));
                        }
                        None => {
                            st.done = true;
                        }
                    }
                }
            },
        )))
    }
}

/// genai 流状态（unfold 状态机）
struct GenaiStreamState<S> {
    stream: S,
    pending: std::collections::VecDeque<StreamEvent>,
    done: bool,
}

/// LLM Provider 解析器：运行期以 llm_providers / llm_models 双表为真源
///
/// 学 fac-ai-rs ADR-033 数据库化语义：会话请求可按名指定 provider/model，
/// 未指定走库内默认（is_default 行，再取首行）；`overrides` 供测试注入
/// Mock（命中即返回，不查库）。每次 resolve 查库即时生效（管理 API 改动
/// 不需重启；GenaiProvider 构建廉价，无缓存）。
pub struct LlmResolver {
    db: sea_orm::DatabaseConnection,
    /// 测试覆盖表：(provider 名, model 名) → 预置 Provider
    overrides: std::sync::Mutex<std::collections::HashMap<(String, String), Arc<dyn LlmProvider>>>,
}

impl LlmResolver {
    /// 绑定数据库构造
    pub fn new(db: &sea_orm::DatabaseConnection) -> Self {
        Self {
            db: db.clone(),
            overrides: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// 注册测试覆盖（provider+model 命中即返回预置实例，不查库）
    pub fn with_override(
        self,
        provider: &str,
        model: &str,
        instance: Arc<dyn LlmProvider>,
    ) -> Self {
        self.overrides
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((provider.to_string(), model.to_string()), instance);
        self
    }

    /// 解析会话指定的 provider/model（None 走库内默认），装配 Provider 实例
    pub async fn resolve(
        &self,
        provider: Option<&str>,
        model: Option<&str>,
    ) -> anyhow::Result<Arc<dyn LlmProvider>> {
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};

        // 1. model 行：显式名 > 库内默认（is_default 行，再取首行）
        let model_row = match model {
            Some(name) => crate::shared::models::llm_model::Entity::find()
                .filter(crate::shared::models::llm_model::Column::Name.eq(name))
                .one(&self.db)
                .await?
                .ok_or_else(|| anyhow::anyhow!("模型 {name} 未登记（llm_models 表）"))?,
            None => {
                let default = crate::shared::models::llm_model::Entity::find()
                    .filter(crate::shared::models::llm_model::Column::IsDefault.eq(true))
                    .one(&self.db)
                    .await?;
                match default {
                    Some(row) => row,
                    None => crate::shared::models::llm_model::Entity::find()
                        .order_by_asc(crate::shared::models::llm_model::Column::CreatedAt)
                        .one(&self.db)
                        .await?
                        .ok_or_else(|| anyhow::anyhow!(
                            "未配置任何 LLM 模型（llm_models 表为空，请经 /api/llm 或种子配置添加）"
                        ))?,
                }
            }
        };
        if !model_row.enabled {
            anyhow::bail!("模型 {} 已停用", model_row.name);
        }

        // 2. provider 行：显式指定名 > model 行所属 provider
        let provider_row = match provider {
            Some(name) => crate::shared::models::llm_provider::Entity::find()
                .filter(crate::shared::models::llm_provider::Column::Name.eq(name))
                .one(&self.db)
                .await?
                .ok_or_else(|| anyhow::anyhow!("provider {name} 未登记（llm_providers 表）"))?,
            None => crate::shared::models::llm_provider::Entity::find_by_id(model_row.provider_id)
                .one(&self.db)
                .await?
                .ok_or_else(|| anyhow::anyhow!("模型 {} 引用的 provider 不存在", model_row.name))?,
        };
        if !provider_row.enabled {
            anyhow::bail!("provider {} 已停用", provider_row.name);
        }

        // 3. 测试覆盖命中（键 (provider 名, model 名)；短路后续构建，避免真实网络客户端）
        if let Some(hit) = self
            .overrides
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(provider_row.name.clone(), model_row.name.clone()))
        {
            return Ok(Arc::clone(hit));
        }

        // 4. 适配器枚举：DB adapter 列存 genai 预设 lower-str，不在预设内即拒绝
        let adapter = LlmAdapter::from_lower_str(&provider_row.adapter).ok_or_else(|| {
            anyhow::anyhow!(
                "provider {} 的适配器 {} 不在 genai 预设内",
                provider_row.name,
                provider_row.adapter
            )
        })?;

        // 5. API Key：api_key_env 指定环境变量 > 库内明文
        let api_key = if let Some(env_name) = &provider_row.api_key_env {
            std::env::var(env_name).map_err(|_| {
                anyhow::anyhow!(
                    "环境变量 {env_name} 未设置（provider {}）",
                    provider_row.name
                )
            })?
        } else if let Some(key) = &provider_row.api_key {
            key.clone()
        } else {
            anyhow::bail!(
                "provider {} 未配置 api-key / api-key-env",
                provider_row.name
            );
        };

        let instance: Arc<dyn LlmProvider> = Arc::new(GenaiProvider::new(
            adapter,
            &provider_row.base_url,
            &api_key,
            &model_row.name,
        )?);
        Ok(instance)
    }
}

/// genai StopReason → 统一字符串
fn map_stop_reason(reason: Option<&GenaiStopReason>) -> String {
    match reason {
        Some(GenaiStopReason::Completed(_)) => "end_turn".to_string(),
        Some(GenaiStopReason::ToolCall(_)) => "tool_use".to_string(),
        Some(GenaiStopReason::MaxTokens(_)) => "max_tokens".to_string(),
        Some(other) => other.raw().to_string(),
        None => "end_turn".to_string(),
    }
}

/// 本项目消息历史 → genai ChatRequest
///
/// system 消息合并到 `ChatRequest.system`；Tool 角色消息经 `ChatMessage::tool`；
/// 空内容消息跳过（空 content 的 assistant 消息多数 provider 拒绝）。
fn convert_history_to_genai(history: &ConversationHistory, tools: &[ToolSpec]) -> ChatRequest {
    let mut system_prompt: Option<String> = None;
    let mut messages: Vec<GenaiChatMessage> = Vec::new();

    for msg in &history.messages {
        let parts = convert_blocks_to_parts(&msg.content);
        if parts.is_empty() {
            continue;
        }
        match msg.role {
            MessageRole::System => {
                let text = msg.text();
                match &mut system_prompt {
                    Some(s) => {
                        s.push('\n');
                        s.push_str(&text);
                    }
                    None => system_prompt = Some(text),
                }
            }
            MessageRole::User => {
                messages.push(GenaiChatMessage::user(MessageContent::from_parts(parts)));
            }
            MessageRole::Assistant => {
                messages.push(GenaiChatMessage::assistant(MessageContent::from_parts(
                    parts,
                )));
            }
            MessageRole::Tool => {
                messages.push(GenaiChatMessage::tool(MessageContent::from_parts(parts)));
            }
        }
    }

    let mut req = ChatRequest::new(messages);
    if let Some(system) = system_prompt {
        req = req.with_system(system);
    }
    for spec in tools {
        let tool = GenaiTool::new(&spec.name)
            .with_description(&spec.description)
            .with_schema(spec.input_schema.clone());
        req = req.append_tool(tool);
    }
    req
}

/// ContentBlock → genai ContentPart
fn convert_blocks_to_parts(blocks: &[ContentBlock]) -> Vec<ContentPart> {
    blocks
        .iter()
        .map(|block| match block {
            ContentBlock::Text { text } => ContentPart::Text(text.clone()),
            ContentBlock::Reasoning { reasoning } => {
                ContentPart::ReasoningContent(reasoning.clone())
            }
            ContentBlock::ToolUse { id, name, input } => ContentPart::ToolCall(GenaiToolCall {
                call_id: id.clone(),
                fn_name: name.clone(),
                fn_arguments: input.clone(),
                thought_signatures: None,
            }),
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                ..
            } => ContentPart::ToolResponse(GenaiToolResponse {
                call_id: tool_use_id.clone(),
                fn_name: None,
                content: content.clone(),
            }),
            // Answer 块不进 LLM 上下文（checkpoint 只加载 batch 非空消息）；防御性转文本
            ContentBlock::Answer { text, .. } => ContentPart::Text(text.clone()),
        })
        .collect()
}

/// 供 LoopEngine / runner 引用的消息构造辅助（保持消息结构单一出口）
pub fn assistant_message(blocks: Vec<ContentBlock>, turn: Option<i32>) -> Message {
    Message {
        role: MessageRole::Assistant,
        content: blocks,
        batch: None,
        turn,
    }
}
