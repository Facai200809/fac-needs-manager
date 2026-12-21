//! gateway 入口：装配点集中，零业务逻辑

use std::sync::Arc;
use std::time::Duration;

use sea_orm::SqlxPostgresConnector;
use sea_orm_migration::MigratorTrait;
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

use fde_needs_manager::gateway::{self, AppState};
use fde_needs_manager::migration::Migrator;
use fde_needs_manager::shared::config::{pg_url_without_stmt_cache, AppConfig};
use fde_needs_manager::shared::models::base::init_snowflake;
use fde_needs_manager::shared::queue::pg_queue;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = AppConfig::load()?;
    init_snowflake(cfg.snowflake.0, cfg.snowflake.1);
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(&cfg.log_level))
        .init();

    // 显式建池：acquire 超时快速失败并踢掉僵尸连接，空闲/寿命到期回收，
    // 避免 PG 闪断后半开连接把池占满导致接口永久挂起
    let pool = PgPoolOptions::new()
        .max_connections(20)
        .acquire_timeout(Duration::from_secs(5))
        .idle_timeout(Duration::from_secs(300))
        .max_lifetime(Duration::from_secs(1800))
        .connect(&pg_url_without_stmt_cache(&cfg.database_url))
        .await?;
    let db = SqlxPostgresConnector::from_sqlx_postgres_pool(pool);
    Migrator::up(&db, None).await?;
    tracing::info!("数据库迁移完成");
    fde_needs_manager::shared::llm::seed_llm_if_empty(&db, &cfg.llm).await?;

    let state = AppState {
        db: db.clone(),
        queue: pg_queue(db),
        cfg: Arc::new(cfg.clone()),
    };
    let router = gateway::build_router(state);

    let listener = tokio::net::TcpListener::bind(&cfg.gateway_bind).await?;
    tracing::info!(bind = %cfg.gateway_bind, "gateway 启动");
    axum::serve(listener, router).await?;
    Ok(())
}
