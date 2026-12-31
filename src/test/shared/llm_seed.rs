//! llm_seed：config.toml 种子写入语义（两表全空才写；幂等）

use sea_orm::EntityTrait;

use crate::shared::config::{AppConfig, LlmConfig, LlmModelConfig, LlmProviderConfig};
use crate::shared::llm::seed_llm_if_empty;
use crate::shared::models::{llm_model, llm_provider};
use crate::test::common::connect_test_db;

/// 构造种子配置（两 provider 两 model，deepseek-chat 默认）
fn seed_cfg() -> LlmConfig {
    LlmConfig {
        default_provider: None,
        default_model: Some("deepseek-chat".to_string()),
        translator_model: None,
        summarizer_model: None,
        providers: vec![
            LlmProviderConfig {
                name: "openai".to_string(),
                adapter: "openai".to_string(),
                base_url: "https://api.openai.com/v1".to_string(),
                api_key: Some("sk-openai".to_string()),
                api_key_env: None,
            },
            LlmProviderConfig {
                name: "deepseek".to_string(),
                adapter: "deepseek".to_string(),
                base_url: "https://api.deepseek.com".to_string(),
                api_key: None,
                api_key_env: Some("DEEPSEEK_API_KEY".to_string()),
            },
        ],
        models: vec![
            LlmModelConfig {
                name: "gpt-4o-mini".to_string(),
                provider: "openai".to_string(),
                default: false,
            },
            LlmModelConfig {
                name: "deepseek-chat".to_string(),
                provider: "deepseek".to_string(),
                default: true,
            },
        ],
    }
}

#[tokio::test]
async fn seed_writes_both_tables_when_empty() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    seed_llm_if_empty(&db, &seed_cfg())
        .await
        .expect("种子应成功");

    let providers = llm_provider::Entity::find()
        .all(&*db)
        .await
        .expect("查 providers");
    assert_eq!(providers.len(), 2);
    let models = llm_model::Entity::find()
        .all(&*db)
        .await
        .expect("查 models");
    assert_eq!(models.len(), 2);

    let ds = models
        .iter()
        .find(|m| m.name == "deepseek-chat")
        .expect("deepseek-chat");
    assert!(ds.is_default, "default-model 名应映射为 is_default");
    let gpt = models
        .iter()
        .find(|m| m.name == "gpt-4o-mini")
        .expect("gpt 行");
    assert!(!gpt.is_default);

    // 引用完整性：model.provider_id 指向对应 provider 行
    let ds_provider = llm_provider::Entity::find_by_id(ds.provider_id)
        .one(&*db)
        .await
        .expect("查 provider")
        .expect("provider 应存在");
    assert_eq!(ds_provider.name, "deepseek");
}

#[tokio::test]
async fn seed_is_idempotent_when_tables_have_rows() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    seed_llm_if_empty(&db, &seed_cfg()).await.expect("首次种子");
    seed_llm_if_empty(&db, &seed_cfg())
        .await
        .expect("二次调用应跳过");
    let providers = llm_provider::Entity::find()
        .all(&*db)
        .await
        .expect("查 providers");
    assert_eq!(providers.len(), 2, "有行时不得重复写入");
}

#[tokio::test]
async fn seed_skips_when_config_empty() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let empty = LlmConfig::default();
    seed_llm_if_empty(&db, &empty)
        .await
        .expect("空配置应静默跳过");
    let providers = llm_provider::Entity::find()
        .all(&*db)
        .await
        .expect("查 providers");
    assert!(providers.is_empty());
}

#[tokio::test]
async fn full_toml_seed_resolves() {
    // config.example.toml 全文应能解析且种子成功（配置与数据库语义闭环）
    let Some(db) = connect_test_db().await else {
        return;
    };
    let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/config.example.toml"))
        .expect("读模板");
    let cfg = AppConfig::from_toml_str(&raw).expect("模板应可解析");
    seed_llm_if_empty(&db, &cfg.llm)
        .await
        .expect("模板种子应成功");
    assert!(
        llm_model::Entity::find()
            .one(&*db)
            .await
            .expect("查")
            .is_some()
    );
}
