//! config_load：TOML 解析 / 双表默认值 / 会话选择 / env 兜底
//!
//! 纯字符串解析测试，不碰进程 env，无竞态。

use crate::shared::config::AppConfig;

const FULL_TOML: &str = r#"
[system]
log-level = "debug"
snowflake-machine-id = 2
snowflake-node-id = 3

[database]
url = "postgresql://u:p@h:5432/db"

[gateway]
host = "0.0.0.0"
port = 9090

[worker]
max-concurrency = 8
poll-interval-ms = 100

[agent]
workspace = "/tmp/fde-ws"
max-turns = 40
max-cost-cny = 30.0

[llm]
default-model = "deepseek-chat"

[[llm.providers]]
name = "openai"
adapter = "openai"
base-url = "https://api.openai.com/v1"
api-key = "sk-openai"

[[llm.providers]]
name = "deepseek"
adapter = "deepseek"
base-url = "https://api.deepseek.com"
api-key-env = "DEEPSEEK_API_KEY"

[[llm.models]]
name = "gpt-4o-mini"
provider = "openai"

[[llm.models]]
name = "deepseek-chat"
provider = "deepseek"

[prototype]
scaffold-root = "scaffold/custom"
npm-path = "/usr/local/bin/npm"
build-timeout-secs = 900
"#;

#[test]
fn full_toml_parses_all_sections() {
    let cfg = AppConfig::from_toml_str(FULL_TOML).expect("解析应成功");
    assert_eq!(cfg.database_url, "postgresql://u:p@h:5432/db");
    assert_eq!(cfg.gateway_bind, "0.0.0.0:9090");
    assert_eq!(cfg.worker_concurrency, 8);
    assert_eq!(cfg.poll_interval_ms, 100);
    assert_eq!(cfg.workspace_root, std::path::PathBuf::from("/tmp/fde-ws"));
    assert_eq!(cfg.log_level, "debug");
    assert_eq!(cfg.snowflake, (2, 3));
    assert_eq!(cfg.agent_max_turns, 40, "[agent].max-turns 应解析");
    assert_eq!(cfg.agent_max_cost_cny, 30.0, "[agent].max-cost-cny 应解析");
    assert_eq!(cfg.prototype.scaffold_root, "scaffold/custom", "[prototype].scaffold-root 应解析");
    assert_eq!(cfg.prototype.npm_path, "/usr/local/bin/npm", "[prototype].npm-path 应解析");
    assert_eq!(cfg.prototype.build_timeout_secs, 900, "[prototype].build-timeout-secs 应解析");
    assert_eq!(cfg.llm.providers.len(), 2);
    assert_eq!(cfg.llm.models.len(), 2);
}

#[test]
fn default_model_resolves_from_explicit_key() {
    let cfg = AppConfig::from_toml_str(FULL_TOML).expect("解析");
    let (p, m) = cfg.llm.resolve_default().expect("默认项应可解析");
    assert_eq!(m, "deepseek-chat");
    assert_eq!(
        p, "deepseek",
        "未设 default-provider 时取 model 行所属 provider"
    );
}

#[test]
fn default_falls_back_to_default_true_row() {
    let toml = FULL_TOML.replace("default-model = \"deepseek-chat\"", "");
    let cfg = AppConfig::from_toml_str(&toml).expect("解析");
    let (p, m) = cfg.llm.resolve_default().expect("应可解析");
    // 无 default-model、无 default=true 行 → 取首行模型
    assert_eq!(m, "gpt-4o-mini");
    assert_eq!(p, "openai");
}

#[test]
fn missing_database_url_rejected() {
    let toml = FULL_TOML.replace("url = \"postgresql://u:p@h:5432/db\"", "url = \"\"");
    let err = AppConfig::from_toml_str(&toml).unwrap_err();
    assert!(
        err.to_string().contains("[database]"),
        "应明确提示缺 url: {err}"
    );
}

#[test]
fn dangling_default_model_rejected() {
    let toml = FULL_TOML.replace(
        "default-model = \"deepseek-chat\"",
        "default-model = \"no-such\"",
    );
    assert!(
        AppConfig::from_toml_str(&toml).is_err(),
        "默认模型不在表内应启动失败"
    );
}

#[test]
fn minimal_toml_uses_defaults() {
    let toml = "[database]\nurl = \"postgresql://x\"\n";
    let cfg = AppConfig::from_toml_str(toml).expect("最小配置应可解析");
    assert_eq!(cfg.gateway_bind, "0.0.0.0:8080");
    assert_eq!(cfg.worker_concurrency, 4);
    assert_eq!(cfg.poll_interval_ms, 500);
    assert_eq!(cfg.workspace_root, std::path::PathBuf::from("./workspace"));
    assert_eq!(cfg.log_level, "info");
    assert_eq!(cfg.snowflake, (0, 1));
    assert_eq!(cfg.agent_max_turns, 24, "max-turns 缺省回退 24");
    assert_eq!(cfg.agent_max_cost_cny, 5.0, "max-cost-cny 缺省回退 5.0");
    assert_eq!(
        cfg.prototype.scaffold_root,
        "scaffold/prototype",
        "[prototype] 缺段回退默认脚手架根"
    );
    assert_eq!(cfg.prototype.npm_path, "npm", "[prototype] 缺段回退系统 npm");
    assert_eq!(cfg.prototype.build_timeout_secs, 600, "[prototype] 缺段回退 600s 构建预算");
    // 空双表：resolve_default 报错（由 worker 启动期校验捕获）
    assert!(cfg.llm.resolve_default().is_err());
}
