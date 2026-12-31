//! 全 crate 唯一配置读取点（coding-rule §5）
//!
//! 学 fac-ai-rs 同款 TOML 配置管理：`config.toml`（kebab-case）分
//! system / database / gateway / worker / agent / llm / prototype 七段；
//! LLM 学其 ADR-033 双表语义——provider 表与 model 表各自成列、
//! model 行内 `default` 标记默认、会话请求可按名指定。
//!
//! env 仍为兜底：`FNM_CONFIG` 指定配置文件路径（默认 ./config.toml），
//! 文件缺失时回退纯 env 模式（DATABASE_URL / LLM_API_KEY）。

use std::path::PathBuf;

/// LLM provider 配置（[[llm.providers]] 行）
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct LlmProviderConfig {
    /// 逻辑名（model 行经 provider 字段引用）
    pub name: String,
    /// genai 适配器：openai / deepseek / anthropic / gemini / ollama
    pub adapter: String,
    pub base_url: String,
    /// API Key 明文（二选一；优先级低于 api-key-env）
    #[serde(default)]
    pub api_key: Option<String>,
    /// 从环境变量读 Key（推荐，避免明文落盘）
    #[serde(default)]
    pub api_key_env: Option<String>,
}

/// LLM model 配置（[[llm.models]] 行）
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct LlmModelConfig {
    /// 模型名（即发送给 provider 的 model 参数）
    pub name: String,
    /// 所属 provider（引用 [[llm.providers]].name）
    pub provider: String,
    /// 默认模型标记（无 default-model 键时取 true 的行，再取首行）
    #[serde(default)]
    pub default: bool,
}

/// [llm] 段：双表 + 默认值
#[derive(Debug, Clone, serde::Deserialize, Default)]
#[serde(rename_all = "kebab-case", default)]
pub struct LlmConfig {
    /// 默认 provider 名（会话未指定时使用）
    #[serde(default)]
    pub default_provider: Option<String>,
    /// 默认 model 名（优先级最高；其次 models 行 default=true；再取首行）
    #[serde(default)]
    pub default_model: Option<String>,
    /// 翻译者模型名（可选；缺省用默认模型。指名 llm_models 表登记行，ADR-016）
    #[serde(default)]
    pub translator_model: Option<String>,
    /// 纪要总结模型名（可选；缺省用默认模型，语义同 translator-model，ADR-017）
    #[serde(default)]
    pub summarizer_model: Option<String>,
    #[serde(default)]
    pub providers: Vec<LlmProviderConfig>,
    #[serde(default)]
    pub models: Vec<LlmModelConfig>,
}

impl LlmConfig {
    /// 解析默认 (provider 名, model 名)
    pub fn resolve_default(&self) -> anyhow::Result<(String, String)> {
        let model = if let Some(m) = &self.default_model {
            m.clone()
        } else {
            self.models
                .iter()
                .find(|m| m.default)
                .or_else(|| self.models.first())
                .map(|m| m.name.clone())
                .ok_or_else(|| anyhow::anyhow!("未配置任何 [[llm.models]]，且无 default-model"))?
        };
        let row = self
            .find_model(&model)
            .ok_or_else(|| anyhow::anyhow!("默认模型 {model} 不在 [[llm.models]] 表中"))?;
        let provider = self
            .default_provider
            .clone()
            .unwrap_or(row.provider.clone());
        self.find_provider(&provider)
            .ok_or_else(|| anyhow::anyhow!("模型 {model} 引用的 provider {provider} 未配置"))?;
        Ok((provider, model))
    }

    /// 按名查 provider 行
    pub fn find_provider(&self, name: &str) -> Option<&LlmProviderConfig> {
        self.providers.iter().find(|p| p.name == name)
    }

    /// 按名查 model 行
    pub fn find_model(&self, name: &str) -> Option<&LlmModelConfig> {
        self.models.iter().find(|m| m.name == name)
    }
}

/// [prototype] 段（ADR-024）：原型构建链路配置，缺段全默认
///
/// 公开类型：步骤 04 的 PrototypeBuildCfg 与步骤 06 的 runner 装配处直接消费，
/// 不经 AppConfig 逐字段拷贝（其他段为私有 File 内嵌，仅本段对外暴露）。
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct PrototypeSection {
    /// 脚手架模板根（worker 落位源；相对 cwd）
    pub scaffold_root: String,
    /// npm 可执行文件路径（2-Cards 的 node 可能走 nvm 非标准 PATH，不假设环境）
    pub npm_path: String,
    /// 单次构建超时（秒），超时杀进程判失败
    pub build_timeout_secs: u64,
}

impl PrototypeSection {
    /// 缺段默认值：脚手架进仓固定路径 + 系统 npm + 10 分钟构建预算
    pub fn with_defaults() -> Self {
        Self {
            scaffold_root: "scaffold/prototype".to_string(),
            npm_path: "npm".to_string(),
            build_timeout_secs: 600,
        }
    }
}

impl Default for PrototypeSection {
    fn default() -> Self {
        Self::with_defaults()
    }
}

/// 追加 `statement-cache-capacity=0` 关闭 sqlx 语句缓存。
///
/// 根因：sqlx 缓存仅按 SQL 文本键控，同一 SQL 两次执行的绑定字面量 Rust 类型不同
/// （sea-orm `.eq(1)` → int4 vs `.eq(x: i64)` → int8）时，缓存命中的 Bind 会发出与
/// 预编译声明类型宽度不符的二进制值，PG 报 08P01 "insufficient data left in message"。
/// 本项目查询量级小，关闭缓存无感知性能损失。详见
/// docs/plans/020-interview-card-closure/review-report.md。
pub fn pg_url_without_stmt_cache(url: &str) -> String {
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}statement-cache-capacity=0")
}

/// 应用配置（bin 入口装配一次，Arc 共享）
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub database_url: String,
    /// 工作空间根目录（[agent].workspace）
    pub workspace_root: PathBuf,
    /// gateway 监听地址（[gateway] host:port）
    pub gateway_bind: String,
    /// worker 并发上限
    pub worker_concurrency: usize,
    /// 队列轮询间隔（毫秒）
    pub poll_interval_ms: u64,
    /// 日志级别
    pub log_level: String,
    /// 雪花 ID 机器/节点位（[system]）
    pub snowflake: (i32, i32),
    /// LLM 双表配置
    pub llm: LlmConfig,
    /// 单次对话最大轮次（[agent].max-turns，默认 24）
    pub agent_max_turns: u32,
    /// interview 模式单 run 轮次预算（[agent].interview-max-turns，默认 6；
    /// 片段驱动短 run，成本闸门）
    pub agent_interview_max_turns: u32,
    /// 单 run 成本预算（[agent].max-cost-cny，默认 5.0 元；重 token 任务如原型需调大）
    pub agent_max_cost_cny: f64,
    /// 移动端点静态 token（[gateway] api-token；None = /api/mobile 全部拒绝，未启用）
    pub gateway_api_token: Option<String>,
    /// 原型构建链路配置（[prototype]，默认见 PrototypeSection）
    pub prototype: PrototypeSection,
}

impl AppConfig {
    /// 入口加载：FNM_CONFIG（默认 ./config.toml）存在则读 TOML（env 可覆盖数据库串），
    /// 否则回退纯 env 模式（DATABASE_URL / LLM_API_KEY 必填）
    pub fn load() -> anyhow::Result<Self> {
        let path = std::env::var("FNM_CONFIG").unwrap_or_else(|_| "config.toml".to_string());
        if std::path::Path::new(&path).exists() {
            let raw = std::fs::read_to_string(&path)
                .map_err(|e| anyhow::anyhow!("读取配置 {path} 失败: {e}"))?;
            let mut cfg = Self::from_toml_str(&raw)
                .map_err(|e| anyhow::anyhow!("解析配置 {path} 失败: {e}"))?;
            // env 覆盖：部署侧不落密钥/连接串进文件时可用
            if let Ok(url) = std::env::var("DATABASE_URL") {
                cfg.database_url = url;
            }
            Ok(cfg)
        } else {
            Self::from_env_fallback()
        }
    }

    /// 解析 TOML 字符串（缺段用默认值；database.url 必填）
    pub fn from_toml_str(raw: &str) -> anyhow::Result<Self> {
        #[derive(serde::Deserialize, Default)]
        #[serde(rename_all = "kebab-case", default)]
        struct File {
            system: SystemSection,
            database: DatabaseSection,
            gateway: GatewaySection,
            worker: WorkerSection,
            agent: AgentSection,
            llm: LlmConfig,
            prototype: PrototypeSection,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "kebab-case", default)]
        struct SystemSection {
            #[serde(rename = "log-level")]
            log_level: String,
            #[serde(rename = "snowflake-machine-id")]
            snowflake_machine_id: i32,
            #[serde(rename = "snowflake-node-id")]
            snowflake_node_id: i32,
        }
        impl Default for SystemSection {
            fn default() -> Self {
                Self {
                    log_level: "info".to_string(),
                    snowflake_machine_id: 0,
                    snowflake_node_id: 1,
                }
            }
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "kebab-case", default)]
        struct DatabaseSection {
            url: String,
        }
        impl Default for DatabaseSection {
            fn default() -> Self {
                Self {
                    url: std::env::var("DATABASE_URL").unwrap_or_default(),
                }
            }
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "kebab-case", default)]
        struct GatewaySection {
            host: String,
            port: u16,
            /// 移动端点静态 token（缺省 None = /api/mobile 全部拒绝）
            api_token: Option<String>,
        }
        impl Default for GatewaySection {
            fn default() -> Self {
                Self {
                    host: "0.0.0.0".to_string(),
                    port: 8080,
                    api_token: None,
                }
            }
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "kebab-case", default)]
        struct WorkerSection {
            #[serde(rename = "max-concurrency")]
            max_concurrency: usize,
            #[serde(rename = "poll-interval-ms")]
            poll_interval_ms: u64,
        }
        impl Default for WorkerSection {
            fn default() -> Self {
                Self {
                    max_concurrency: 4,
                    poll_interval_ms: 500,
                }
            }
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "kebab-case", default)]
        struct AgentSection {
            workspace: String,
            /// 单次对话最大轮次（预算护栏；默认 24）
            #[serde(rename = "max-turns")]
            max_turns: u32,
            /// interview 模式单 run 轮次预算（默认 6）
            #[serde(rename = "interview-max-turns")]
            interview_max_turns: u32,
            /// 单 run 成本预算，元（默认 5.0）
            #[serde(rename = "max-cost-cny")]
            max_cost_cny: f64,
        }
        impl Default for AgentSection {
            fn default() -> Self {
                Self {
                    workspace: "./workspace".to_string(),
                    max_turns: 24,
                    interview_max_turns: 6,
                    max_cost_cny: 5.0,
                }
            }
        }

        let file: File = toml::from_str(raw)?;
        if file.database.url.is_empty() {
            anyhow::bail!("缺少 [database] url（或环境变量 DATABASE_URL）");
        }
        let cfg = Self {
            database_url: file.database.url,
            workspace_root: PathBuf::from(file.agent.workspace),
            gateway_bind: format!("{}:{}", file.gateway.host, file.gateway.port),
            worker_concurrency: file.worker.max_concurrency.max(1),
            poll_interval_ms: file.worker.poll_interval_ms,
            log_level: file.system.log_level,
            snowflake: (
                file.system.snowflake_machine_id,
                file.system.snowflake_node_id,
            ),
            llm: file.llm,
            agent_max_turns: file.agent.max_turns,
            agent_interview_max_turns: file.agent.interview_max_turns,
            agent_max_cost_cny: file.agent.max_cost_cny,
            gateway_api_token: file.gateway.api_token,
            prototype: file.prototype,
        };
        // 启动期校验 LLM 双表可解析出默认项（配置错误立即失败，不留到首个 job）
        if !cfg.llm.models.is_empty() {
            cfg.llm.resolve_default()?;
        }
        Ok(cfg)
    }

    /// 纯 env 回退模式（无 config.toml 时；单 provider 单 model）
    fn from_env_fallback() -> anyhow::Result<Self> {
        let database_url = std::env::var("DATABASE_URL").map_err(|_| {
            anyhow::anyhow!("缺少配置文件 config.toml，且环境变量 DATABASE_URL 未设置")
        })?;
        let llm_provider = std::env::var("LLM_PROVIDER").unwrap_or_else(|_| "openai".to_string());
        Ok(Self {
            database_url,
            workspace_root: PathBuf::from(
                std::env::var("WORKSPACE_ROOT").unwrap_or_else(|_| "./workspace".to_string()),
            ),
            gateway_bind: std::env::var("GATEWAY_BIND")
                .unwrap_or_else(|_| "0.0.0.0:8080".to_string()),
            worker_concurrency: std::env::var("WORKER_CONCURRENCY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(4),
            poll_interval_ms: std::env::var("POLL_INTERVAL_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(500),
            log_level: std::env::var("LOG_LEVEL").unwrap_or_else(|_| "info".to_string()),
            snowflake: (0, 1),
            agent_max_turns: 24,
            agent_interview_max_turns: 6,
            agent_max_cost_cny: 5.0,
            gateway_api_token: std::env::var("GATEWAY_API_TOKEN").ok(),
            prototype: PrototypeSection::default(),
            llm: LlmConfig {
                default_provider: Some(llm_provider.clone()),
                translator_model: None,
                summarizer_model: None,
                default_model: Some(
                    std::env::var("LLM_MODEL").unwrap_or_else(|_| "gpt-4o-mini".to_string()),
                ),
                providers: vec![LlmProviderConfig {
                    name: llm_provider.clone(),
                    adapter: llm_provider,
                    base_url: std::env::var("LLM_BASE_URL")
                        .unwrap_or_else(|_| "https://api.openai.com/v1/".to_string()),
                    api_key: None,
                    api_key_env: None,
                }],
                models: vec![],
            },
        })
    }
}
