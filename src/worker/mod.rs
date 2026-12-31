//! worker：job 消费主循环与 run 调度

pub mod questionnaire;
pub mod queue;
pub mod runner;
pub mod scaffold;

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;

use crate::worker::runner::WorkerDeps;

/// reclaim 周期（毫秒）：claimed 超过 5 分钟未完成的 job 视为僵尸
const RECLAIM_INTERVAL_MS: u64 = 60_000;
const RECLAIM_STALE_OLDER_THAN_MS: i64 = 5 * 60_000;

/// 消费主循环：并发信号量 + 轮询 claim + 周期 reclaim_stale
///
/// `shutdown` 置 true 后停止 claim，并等待在途 job 全部完成（优雅退出）。
pub async fn run_loop(deps: WorkerDeps, mut shutdown: watch::Receiver<bool>) -> anyhow::Result<()> {
    let semaphore = Arc::new(Semaphore::new(deps.cfg.worker_concurrency));
    let mut jobs: JoinSet<()> = JoinSet::new();
    let mut last_reclaim = Instant::now() - Duration::from_millis(RECLAIM_INTERVAL_MS);

    loop {
        if *shutdown.borrow() {
            break;
        }

        // 周期回收僵尸 job（worker 崩溃后由任一存活 worker 接管）
        if last_reclaim.elapsed() >= Duration::from_millis(RECLAIM_INTERVAL_MS) {
            match deps.queue.reclaim_stale(RECLAIM_STALE_OLDER_THAN_MS).await {
                Ok(n) if n > 0 => tracing::info!(reclaimed = n, "reclaim_stale 完成"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "reclaim_stale 失败"),
            }
            last_reclaim = Instant::now();
        }

        // 有并发余量时尝试 claim
        if semaphore.clone().try_acquire_owned().is_ok() {
            match deps.queue.claim().await {
                Ok(Some(job)) => {
                    let permit = semaphore
                        .clone()
                        .try_acquire_owned()
                        .map_err(|e| anyhow::anyhow!("并发信号量异常: {e}"))?;
                    jobs.spawn(run_job(deps.clone(), job, permit));
                    continue;
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(error = %e, "claim 失败"),
            }
        }

        // 空转等待：轮询间隔或 shutdown 竞争
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(deps.cfg.poll_interval_ms)) => {}
            _ = shutdown.changed() => break,
        }
    }

    // 优雅退出：等待全部在途 job
    while jobs.join_next().await.is_some() {}
    tracing::info!("worker 消费循环已退出");
    Ok(())
}

/// 单 job 包装：释放并发许可
async fn run_job(
    deps: WorkerDeps,
    job: crate::shared::models::agent_run_job::Model,
    permit: tokio::sync::OwnedSemaphorePermit,
) {
    if let Err(e) = runner::run_one(&deps, job).await {
        tracing::warn!(error = %e, "run_one 执行失败");
    }
    drop(permit);
}
