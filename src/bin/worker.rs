//! worker 入口：装配点集中，零业务逻辑
//!
//! LLM 经 LlmResolver 按会话指定（payload.provider/model）或配置默认装配。

use std::sync::Arc;
use std::time::Duration;

use sea_orm::SqlxPostgresConnector;
use sea_orm_migration::MigratorTrait;
use sqlx::postgres::PgPoolOptions;
use tokio::sync::watch;
use tracing_subscriber::EnvFilter;

use fde_needs_manager::agent::provider::LlmResolver;
use fde_needs_manager::migration::Migrator;
use fde_needs_manager::shared::config::{AppConfig, pg_url_without_stmt_cache};
use fde_needs_manager::shared::models::base::init_snowflake;
use fde_needs_manager::shared::queue::pg_queue;
use fde_needs_manager::worker::run_loop;
use fde_needs_manager::worker::runner::WorkerDeps;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = AppConfig::load()?;
    init_snowflake(cfg.snowflake.0, cfg.snowflake.1);
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(&cfg.log_level))
        .init();

    // 与 gateway 一致的显式池配置：PG 闪断后僵尸连接可被快速踢掉重建
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .idle_timeout(Duration::from_secs(300))
        .max_lifetime(Duration::from_secs(1800))
        .connect(&pg_url_without_stmt_cache(&cfg.database_url))
        .await?;
    let db = SqlxPostgresConnector::from_sqlx_postgres_pool(pool);
    Migrator::up(&db, None).await?;
    tracing::info!("数据库迁移完成");
    fde_needs_manager::shared::llm::seed_llm_if_empty(&db, &cfg.llm).await?;

    // 启动期检查库内 LLM 双表（表空仅告警——可经 /api/llm 后配）
    use sea_orm::EntityTrait;
    if fde_needs_manager::shared::models::llm_model::Entity::find()
        .one(&db)
        .await?
        .is_none()
    {
        tracing::warn!(
            "llm_models 表为空：请经 /api/llm 登记 provider/model 或在 config.toml 种子后重启"
        );
    } else {
        tracing::info!("LLM 资源就绪（以数据库为真源）");
    }

    let deps = WorkerDeps {
        db: db.clone(),
        queue: pg_queue(db.clone()),
        cfg: Arc::new(cfg.clone()),
        llm: Arc::new(LlmResolver::new(&db)),
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let loop_handle = tokio::spawn(run_loop(deps, shutdown_rx));

    // SIGINT / SIGTERM 优雅退出
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = sigterm.recv() => {}
    }
    tracing::info!("收到退出信号，等待在途 job 完成");
    let _ = shutdown_tx.send(true);
    let _ = loop_handle.await;
    Ok(())
}
