//! LLM 资源数据库化辅助：首次种子写入
//!
//! 运行期以 llm_providers / llm_models 两表为真源（学 fac-ai-rs ADR-033）；
//! config.toml [llm] 段仅在两表全空时作为种子写入一次。

use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, Set, TransactionTrait};

use crate::shared::config::LlmConfig;
use crate::shared::models::{base::now_millis, llm_model, llm_provider};

/// 两表全空且 TOML 配置了双表时写入种子（幂等；已行管理 API 接管）
pub async fn seed_llm_if_empty(
    db: &DatabaseConnection,
    llm: &LlmConfig,
) -> anyhow::Result<()> {
    // 任何一张表有行即视为已初始化
    let seeded = llm_model::Entity::find().one(db).await?.is_some()
        || llm_provider::Entity::find().one(db).await?.is_some();
    if seeded || llm.providers.is_empty() {
        return Ok(());
    }

    let txn = db.begin().await?;
    let now = now_millis();
    let mut name_to_id = std::collections::HashMap::new();
    for p in &llm.providers {
        let active = llm_provider::ActiveModel {
            id: Set(crate::shared::models::base::next_id()),
            name: Set(p.name.clone()),
            adapter: Set(p.adapter.clone()),
            base_url: Set(p.base_url.clone()),
            api_key: Set(p.api_key.clone()),
            api_key_env: Set(p.api_key_env.clone()),
            enabled: Set(true),
            created_at: Set(now),
            updated_at: Set(now),
        };
        let model = active.insert(&txn).await?;
        name_to_id.insert(p.name.clone(), model.id);
    }
    for m in &llm.models {
        let Some(&provider_id) = name_to_id.get(&m.provider) else {
            anyhow::bail!("种子模型 {} 引用的 provider {} 不存在", m.name, m.provider);
        };
        let is_default = m.default || llm.default_model.as_deref() == Some(m.name.as_str());
        llm_model::ActiveModel {
            id: Set(crate::shared::models::base::next_id()),
            name: Set(m.name.clone()),
            provider_id: Set(provider_id),
            is_default: Set(is_default),
            enabled: Set(true),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&txn)
        .await?;
    }
    txn.commit().await?;
    tracing::info!(
        providers = llm.providers.len(),
        models = llm.models.len(),
        "LLM 双表种子写入完成（此后以数据库为真源）"
    );
    Ok(())
}
