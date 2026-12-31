//! run_loop：并发 claim 不重复 / reclaim_stale 回收僵尸 job
//! （FDE_TEST_DATABASE_URL 活体库）

use std::sync::Arc;
use std::time::Duration;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::json;
use tokio::sync::watch;

use crate::shared::models::agent_run::{Column as RunColumn, Entity as RunEntity};
use crate::shared::queue::NewJob;
use crate::test::common::{MockProvider, connect_test_db, step_text};
use crate::worker::run_loop;
use crate::worker::runner::WorkerDeps;

#[tokio::test]
async fn run_loop_claims_and_processes_jobs() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws_root = std::env::temp_dir().join(format!("fde-run-loop-{}", std::process::id()));
    let project_id = 996_001;

    // 预置 2 个 Start job
    let queue = crate::shared::queue::pg_queue(db.clone());
    for i in 0..2 {
        queue
            .enqueue(NewJob {
                project_id,
                kind: crate::shared::models::agent_run_job::JobKind::Start,
                payload: Some(json!({ "content": format!("需求{i}"), "batch": i + 1 })),
            })
            .await
            .expect("入队");
    }

    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let llm = crate::test::common::test_resolver(
        &db,
        Arc::new(MockProvider::new(vec![
            step_text("整理一"),
            step_text("整理二"),
        ])),
    )
    .await;
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg,
        llm,
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let handle = tokio::spawn(run_loop(deps, shutdown_rx));

    // 等待处理完成（轮询 run 行出现 2 个 completed）
    let mut completed_runs = 0;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let runs = RunEntity::find()
            .filter(RunColumn::ProjectId.eq(project_id))
            .all(&*db)
            .await
            .expect("查询 run");
        completed_runs = runs.iter().filter(|r| r.status == "completed").count();
        if completed_runs == 2 {
            break;
        }
    }
    let _ = shutdown_tx.send(true);
    let _ = handle.await;

    assert_eq!(completed_runs, 2, "两个 job 都应被消费且收口");

    std::fs::remove_dir_all(&ws_root).ok();
}

#[tokio::test]
async fn run_loop_shutdown_stops_claiming() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws_root =
        std::env::temp_dir().join(format!("fde-run-loop-shutdown-{}", std::process::id()));

    let queue = crate::shared::queue::pg_queue(db.clone());
    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let llm =
        crate::test::common::test_resolver(&db, Arc::new(MockProvider::new(vec![step_text("x")])))
            .await;
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg,
        llm,
    };
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let handle = tokio::spawn(run_loop(deps, shutdown_rx));
    tokio::time::sleep(Duration::from_millis(150)).await;
    let _ = shutdown_tx.send(true);
    // 轮询等待退出（固定 sleep 在全量并发下会偶发超时）
    let mut exited = false;
    for _ in 0..50 {
        if handle.is_finished() {
            exited = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(exited, "shutdown 后消费循环应退出");

    std::fs::remove_dir_all(&ws_root).ok();
}
