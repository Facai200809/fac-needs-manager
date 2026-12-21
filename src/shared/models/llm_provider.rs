//! llm_providers 实体：LLM provider 资源（学 fac-ai-rs ADR-033 数据库化）
//!
//! 运行期以数据库为真源；config.toml [llm] 段仅作首次种子；管理走 /api/llm。

use sea_orm::entity::prelude::*;

/// provider 资源表（api_key v1 明文落库；RSA 加密属后续阶段）
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "llm_providers")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    /// 逻辑名（model 行经 provider_id 引用；唯一）
    pub name: String,
    /// genai 适配器：openai / deepseek / anthropic / gemini / ollama
    pub adapter: String,
    pub base_url: String,
    /// API Key（优先级低于 api_key_env）
    pub api_key: Option<String>,
    /// 从环境变量读 Key（推荐，明文不落盘）
    pub api_key_env: Option<String>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
