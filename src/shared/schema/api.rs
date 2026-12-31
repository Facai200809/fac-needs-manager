//! REST API DTO（serde camelCase，与前端协议对齐）

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 项目出参
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProjectOut {
    pub id: i64,
    pub name: String,
    pub description: String,
    /// 管线模式（ADR-018）：questionnaire / interview
    pub mode: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 项目编辑入参（改名 / 改描述；name 去首尾空白后不得为空）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProjectUpdateIn {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// 发送对话入参
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChatIn {
    pub content: String,
    /// 会话级 LLM 指定：provider 名（缺省走配置默认）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// 会话级 LLM 指定：model 名（缺省走配置默认）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// 发送对话应答（202：已入队）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChatAck {
    pub project_id: i64,
    pub job_id: i64,
    pub job_kind: String,
}

/// 消息出参
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChatOut {
    pub id: i64,
    pub role: String,
    /// ContentBlock 数组原样透出
    pub content: Value,
    pub run_id: Option<i64>,
    pub batch: Option<i32>,
    pub turn: Option<i32>,
    pub created_at: i64,
}

/// 需求条目出参（看板）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RequirementOut {
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub story: String,
    pub acceptance_criteria: Value,
    pub status: String,
    pub version: i32,
    /// 条目归属基线（物化模型：前端据 baselineId 判断"此行属于哪个周期"）
    pub baseline_id: i64,
    /// 跨周期同一性（首行 = 自身 id，副本继承；供将来跨周期演进视图）
    pub origin_id: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 用户侧条目动作入参（confirm/rollback/retire 共用）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RequirementActionIn {
    /// 废弃必填（人话理由，落 baseline_items.rationale）；confirm/rollback 可空
    #[serde(default)]
    pub rationale: Option<String>,
}

/// 追溯来源出参
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RequirementSourceOut {
    pub id: i64,
    pub kind: String,
    pub ref_id: i64,
    pub quote: Option<String>,
    /// kind=fragment 时填充（查片段行）：录音跳转定位三要素（ADR-018）
    pub fragment: Option<FragmentRefDto>,
    pub created_at: i64,
}

/// 片段溯源定位三要素（web 详情抽屉/PAD 复核跳录音用）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FragmentRefDto {
    /// 项目内片段序号
    pub seq: i32,
    /// 片段起始秒（相对录音文件起点）
    pub start_sec: Option<i32>,
    /// 片段结束秒
    pub end_sec: Option<i32>,
}

/// 澄清问答出参
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ClarificationOut {
    pub id: i64,
    pub question: String,
    pub options: Option<Value>,
    pub answer: Option<String>,
    pub status: String,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}

/// 需求详情出参（含 sources / clarifications）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RequirementDetail {
    #[serde(flatten)]
    pub requirement: RequirementOut,
    pub sources: Vec<RequirementSourceOut>,
    pub clarifications: Vec<ClarificationOut>,
}

/// 变更登记出参（基线详情/进度用）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BaselineItemOut {
    pub id: i64,
    pub requirement_id: i64,
    /// add / modify / retire
    pub operation: String,
    pub rationale: String,
    pub before_version: Option<i32>,
    pub created_at: i64,
}

/// 基线出参（含变更登记与进度；pendingCount 现算不落列，与问卷进度口径同哲学）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BaselineOut {
    pub id: i64,
    pub project_id: i64,
    pub version_no: i32,
    /// open / sealed
    pub status: String,
    pub snapshot: Value,
    pub diff_from: Option<Value>,
    /// 变更登记明细（按 created_at 升序）
    pub items: Vec<BaselineItemOut>,
    /// 未确认条目数（open 基线内 status = drafted 的数量，现算；副本 confirmed 不计）
    pub pending_count: i64,
    pub created_at: i64,
}

// ── LLM 资源管理（学 fac-ai-rs ADR-033 数据库化：provider / model 双表） ──

/// LLM 适配器枚举：与 genai 0.6 `AdapterKind` 预设一一对应（lower-str 序列化）。
///
/// - `openai` / `anthropic` / `ollama` 是"通用协议"适配器（可指向任意兼容网关），
///   登记时必须提供 base_url
/// - 其余预设 genai 内置默认 endpoint，base_url 可留空；`zai` 预设下模型名带
///   `zai_coding::` 前缀（如 `zai_coding::glm-4.6`）会自动路由到智谱 coding
///   plan endpoint（api.z.ai/api/coding/paas/v4）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LlmAdapter {
    /// 通用 OpenAI 兼容协议（需 base_url）
    OpenAi,
    /// OpenAI Responses API
    OpenAiResp,
    Gemini,
    /// 通用 Anthropic 兼容协议（需 base_url）
    Anthropic,
    Fireworks,
    Together,
    Groq,
    Aihubmix,
    Mimo,
    Moonshot,
    Nebius,
    Xai,
    DeepSeek,
    /// 智谱 z.ai 平台（模型名 `zai_coding::glm-4.6` 走 coding plan endpoint）
    Zai,
    /// 智谱国内开放平台（open.bigmodel.cn）
    BigModel,
    Aliyun,
    Baidu,
    Cohere,
    /// 本地 Ollama（需 base_url，默认 http://localhost:11434）
    Ollama,
    OllamaCloud,
    Vertex,
    GithubCopilot,
    OpenCodeGo,
    BedrockApi,
    OpenRouter,
    MiniMax,
}

// serde 手写实现：序列化为 genai 预设 lower-str（derive 会用变体名 "OpenAi"，与
// 契约/前端约定不符，且 rename_all 派生得不到 "openai"/"openai_resp" 这类值）
impl serde::Serialize for LlmAdapter {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_lower_str())
    }
}

impl<'de> serde::Deserialize<'de> for LlmAdapter {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        LlmAdapter::from_lower_str(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("未知适配器预设: {s}")))
    }
}

impl LlmAdapter {
    /// 全部预设（前端下拉顺序与文案来源）
    pub const ALL: &'static [LlmAdapter] = &[
        LlmAdapter::OpenAi,
        LlmAdapter::Anthropic,
        LlmAdapter::Ollama,
        LlmAdapter::DeepSeek,
        LlmAdapter::Zai,
        LlmAdapter::BigModel,
        LlmAdapter::Gemini,
        LlmAdapter::OpenAiResp,
        LlmAdapter::Moonshot,
        LlmAdapter::Aliyun,
        LlmAdapter::Baidu,
        LlmAdapter::Xai,
        LlmAdapter::Groq,
        LlmAdapter::Fireworks,
        LlmAdapter::Together,
        LlmAdapter::Cohere,
        LlmAdapter::MiniMax,
        LlmAdapter::Aihubmix,
        LlmAdapter::Mimo,
        LlmAdapter::Nebius,
        LlmAdapter::OllamaCloud,
        LlmAdapter::OpenRouter,
        LlmAdapter::Vertex,
        LlmAdapter::GithubCopilot,
        LlmAdapter::OpenCodeGo,
        LlmAdapter::BedrockApi,
    ];

    /// genai 预设 lower-str（与 genai AdapterKind::as_lower_str 一致）
    pub fn as_lower_str(&self) -> &'static str {
        match self {
            LlmAdapter::OpenAi => "openai",
            LlmAdapter::OpenAiResp => "openai_resp",
            LlmAdapter::Gemini => "gemini",
            LlmAdapter::Anthropic => "anthropic",
            LlmAdapter::Fireworks => "fireworks",
            LlmAdapter::Together => "together",
            LlmAdapter::Groq => "groq",
            LlmAdapter::Aihubmix => "aihubmix",
            LlmAdapter::Mimo => "mimo",
            LlmAdapter::Moonshot => "moonshot",
            LlmAdapter::Nebius => "nebius",
            LlmAdapter::Xai => "xai",
            LlmAdapter::DeepSeek => "deepseek",
            LlmAdapter::Zai => "zai",
            LlmAdapter::BigModel => "bigmodel",
            LlmAdapter::Aliyun => "aliyun",
            LlmAdapter::Baidu => "baidu",
            LlmAdapter::Cohere => "cohere",
            LlmAdapter::Ollama => "ollama",
            LlmAdapter::OllamaCloud => "ollama_cloud",
            LlmAdapter::Vertex => "vertex",
            LlmAdapter::GithubCopilot => "github_copilot",
            LlmAdapter::OpenCodeGo => "opencode_go",
            LlmAdapter::BedrockApi => "bedrock_api",
            LlmAdapter::OpenRouter => "open_router",
            LlmAdapter::MiniMax => "minimax",
        }
    }

    /// genai 预设 lower-str → 枚举（未知值 None）
    pub fn from_lower_str(s: &str) -> Option<Self> {
        const ALL: &[LlmAdapter] = LlmAdapter::ALL;
        ALL.iter().copied().find(|a| a.as_lower_str() == s)
    }

    /// 通用协议适配器：genai 默认 endpoint 无业务意义，登记时必须提供 base_url
    pub fn requires_base_url(&self) -> bool {
        matches!(
            self,
            LlmAdapter::OpenAi | LlmAdapter::Anthropic | LlmAdapter::Ollama
        )
    }
}

/// provider 登记入参（api_key 与 api_key_env 二选一，env 优先；
/// 仅通用协议适配器必填 base_url，其余预设可留空走 genai 默认 endpoint）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LlmProviderIn {
    pub name: String,
    pub adapter: LlmAdapter,
    #[serde(default)]
    pub base_url: String,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
}

/// provider 出参（api-key 脱敏为 apiKeySet）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LlmProviderOut {
    pub id: i64,
    pub name: String,
    pub adapter: String,
    pub base_url: String,
    pub api_key_set: bool,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// model 登记入参（provider 为逻辑名；isDefault 置真时清零其他默认）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelIn {
    pub name: String,
    pub provider: String,
    pub is_default: Option<bool>,
}

/// model 出参
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelOut {
    pub id: i64,
    pub name: String,
    /// 所属 provider 逻辑名
    pub provider: String,
    pub provider_id: i64,
    pub is_default: bool,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// provider 编辑入参（name 不可改；api_key / api_key_env 为 None 表示保持不变，
/// Some(空串) 表示清除，Some(非空) 表示更新）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LlmProviderUpdateIn {
    pub adapter: LlmAdapter,
    #[serde(default)]
    pub base_url: String,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
}

/// model 编辑入参（改名 / 换 provider / 设默认）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelUpdateIn {
    pub name: String,
    pub provider: String,
    pub is_default: Option<bool>,
}

/// 可用模型探测入参：key 来源 api_key_env > api_key > provider 行内存储（编辑已登记 provider 时）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProbeModelsIn {
    pub adapter: LlmAdapter,
    #[serde(default)]
    pub base_url: String,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
    /// 已登记 provider 名（apiKey/apiKeyEnv 均未传时回退到库内 key）
    pub provider: Option<String>,
}

/// 可用模型探测出参（去重排序后的模型 id 列表）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProbeModelsOut {
    pub models: Vec<String>,
}

// ── 产物（ADR-012 去版本化归属基线） ──

/// 产物出参（版本展示 = baselineVersionNo 联查，产物自身无版本语义）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactOut {
    pub id: i64,
    pub baseline_id: i64,
    /// 归属基线的周期号（baseline{n} 展示）
    pub baseline_version_no: i32,
    /// 类型存储串（srs / prd / user_story / use_case_set / acceptance）
    pub artifact_type: String,
    /// 中文类型名
    pub type_label: String,
    /// 人读展示名（预览卡片标题）
    pub file_name: String,
    /// workspace 内相对路径（机器真源）
    pub relative_path: String,
    pub created_at: i64,
    pub updated_at: i64,
}

// ── 产品原型（ADR-021） ──

/// POST /api/projects/{id}/prototype 入参
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PrototypeGenerateIn {
    /// 目标基线；缺省 = 最新 sealed 基线
    pub baseline_id: Option<i64>,
    /// 迭代指令占位（ADR-021）——v1 恒 None，有值语义 = 对既有原型增量修改
    pub instruction: Option<String>,
}

/// 202 响应（受理成功）
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PrototypeGenerateAck {
    pub job_id: i64,
    pub baseline_id: i64,
}

// ── 问卷（ADR-009 问答独立存库） ──

/// 问卷题目出参
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct QuestionnaireItemOut {
    pub id: i64,
    pub question_key: String,
    pub sort_order: i32,
    pub question: String,
    /// 快捷选项字符串数组
    pub options: Option<Value>,
    pub multi_select: bool,
    pub answer: Option<String>,
    pub answer_text: Option<String>,
    /// 人话版题面（None=未翻译，前端 fallback question）
    pub display_question: Option<String>,
    /// 人话版选项（前缀下标对齐 options，末尾可含「你帮我定」逃生选项）
    pub display_options: Option<Value>,
    /// 用户实际提交的答案文本（回显用；None=未答/旧轮）
    pub display_answer: Option<String>,
    /// 答案来源（user / meeting；None=旧数据，ADR-017 决策 3）
    pub answer_source: Option<String>,
    /// unanswered / answered / skipped
    pub status: String,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}

/// 问卷进度（answered 口径 = status ∈ {answered, skipped}：跳过视为完成，否则永远无法答满提交）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct QuestionnaireProgressOut {
    pub answered: i64,
    pub total: i64,
}

/// 问卷轮次出参（含题目与进度；进度由 gateway 现算，避免进度列与 items 状态双真源）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct QuestionnaireRoundOut {
    pub id: i64,
    pub run_id: i64,
    pub batch: i32,
    pub turn: Option<i32>,
    pub summary: Option<String>,
    /// collecting / submitted / superseded / invalidated
    pub status: String,
    pub progress: QuestionnaireProgressOut,
    /// sort_order 升序
    pub items: Vec<QuestionnaireItemOut>,
    pub created_at: i64,
    pub submitted_at: Option<i64>,
}

/// 提交答卷单项
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SubmitAnswerItem {
    pub question_key: String,
    /// skip=true 时可空
    pub answer: String,
    /// 显式跳过（Q4 决议）；缺省 false
    #[serde(default)]
    pub skip: bool,
}

/// 提交答卷入参
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SubmitAnswersIn {
    pub answers: Vec<SubmitAnswerItem>,
    /// 答卷附言（落 items.answer_text）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// 会话级 LLM 指定（透传 Resume payload，语义同 ChatIn）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// 提交答卷应答（202：已受理；roundClosed=true 表示本轮已全部条目终态并自动收口，
/// 此刻才发生了对话联动）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SubmitAck {
    pub round_id: i64,
    pub job_id: i64,
    /// resume / start / none（未联动时 none，job_id=0）
    pub job_kind: String,
    /// 本轮是否已全部条目终态并自动收口
    pub round_closed: bool,
}

// ── 移动端点（ADR-017 安卓云会议接入，/api/mobile 路由组） ──

/// 移动端片段上行入参
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MeetingTranscriptIn {
    /// ASR 转写片段原文
    pub content: String,
}

/// 片段上行应答（202：已落库并入队总结）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MeetingTranscriptAck {
    pub fragment_id: i64,
    pub job_id: i64,
    /// 项目内片段序号（1 起）
    pub seq: i32,
}

// ── 访谈模式端点（ADR-018，/api/mobile 路由组） ──

/// 访谈分段入参（ASR 说话人分段）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InterviewSegmentIn {
    /// ASR 说话人标签："用户A"
    pub speaker: String,
    /// 分段起始秒（相对录音文件起点，与录音 chunk 同一起点）
    pub start_sec: i32,
    pub end_sec: i32,
    /// 分段转写文本
    pub text: String,
}

/// 访谈片段上报入参
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InterviewReportIn {
    pub segments: Vec<InterviewSegmentIn>,
}

/// 访谈上报应答（202：已落库并入队 Start）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct InterviewReportAck {
    pub fragment_id: i64,
    pub seq: i32,
    pub job_id: i64,
}

/// 录音 chunk 上行应答（202：已落盘）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RecordingChunkAck {
    pub seq: i32,
    pub start_sec: i32,
    pub end_sec: i32,
}

/// 题卡出参（题卡双通道：SSE 推送与 GET 历史共用，ADR-018 决策 5；
/// 闭合机制修订 2026-12-11：answered 为题卡表真实状态，answer_summary 随行）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct QuestionCardDto {
    /// 题卡 tool_result 消息 id（after 游标锚点，兼容保留；表行未回填时 = 0）
    pub message_id: i64,
    /// 题卡表行 id（interview_answer 闭合引用锚点，前端 key 建议换用此字段）
    pub card_id: i64,
    /// 卡片状态 ask / listen / wrap_up / answered（表内真实状态）
    pub status: String,
    /// status == "answered"（真实状态读取，非读侧推导；wrap_up 卡恒 false）
    pub answered: bool,
    /// 照读主问题（listen 态为空串）
    pub main: String,
    /// 备用问法（≤2）
    pub follow_ups: Vec<String>,
    /// 答案摘要（interview_answer 闭合时写入；未闭合不序列化）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer_summary: Option<String>,
    pub created_at: i64,
}

/// 完整性审计记录 DTO（ADR-015，009 audits 接口消费）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AuditDto {
    pub id: i64,
    pub baseline_id: Option<i64>,
    pub batch: i32,
    pub turn: i32,
    /// closed 维度数（0~7）
    pub closed_count: i32,
    /// 七维判定（dimensions JSON 解析后的结构化形态，维度名服务端映射——前端零拷贝）
    pub dimensions: Vec<DimensionAuditDto>,
    pub summary: Option<String>,
    /// active / replaced（列表含 replaced 历史，审计演化可追溯）
    pub status: String,
    pub created_at: i64,
}

/// 单维审计 DTO（维度 key + 中文名 + 判定 + 证据 + 缺口）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DimensionAuditDto {
    /// 七维 key（audit_domain::AUDIT_DIMENSIONS）
    pub key: String,
    /// 维度中文名（服务端从 AUDIT_DIMENSIONS 映射，前端直用）
    pub name: String,
    /// closed / partial / blank
    pub status: String,
    pub evidence_ids: Vec<i64>,
    pub gaps: Vec<GapDto>,
}

/// 缺口 DTO（缺口行携带行级 id/status/closeNote——窗口②驳回闭合按 id 定位）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GapDto {
    pub id: i64,
    /// 七维 key
    pub dimension: String,
    pub description: String,
    pub suggestion: String,
    /// open / asking / closed
    pub status: String,
    /// 闭合依据原文（用户答卷 / 窗口②驳回备注 / "后续审计闭合"）
    pub close_note: Option<String>,
}

/// 窗口②驳回闭合入参（note 必填非空——驳回必须带依据，ADR-014）
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CloseGapIn {
    pub note: String,
}
