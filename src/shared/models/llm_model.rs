//! llm_models 实体：LLM model 资源（学 fac-ai-rs ADR-033 数据库化）

use sea_orm::entity::prelude::*;

/// model 资源表（唯一默认语义由查询 ORDER BY is_default DESC, created_at 保证）
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "llm_models")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    /// 模型名（发送给 provider 的 model 参数；唯一）
    pub name: String,
    /// 所属 provider（引用 llm_providers.id）
    pub provider_id: i64,
    pub is_default: bool,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
