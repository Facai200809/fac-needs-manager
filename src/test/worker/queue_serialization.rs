//! queue_serialization：claim 同项目互斥（ADR-017 决策 6，run 串行的唯一闸口）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: src::shared::queue::PgJobQueue::claim

use std::time::Duration;

use sea_orm::EntityTrait;

use crate::shared::models::agent_run_job::{Entity as JobEntity, JobKind, JobStatus};
use crate::shared::queue::{JobQueue, NewJob, PgJobQueue};
use crate::test::common::connect_test_db;

/// 入队（间隔 2ms 保证 created_at 严格递增，FIFO 断言顺序确定）
async fn enqueue(queue: &PgJobQueue, project_id: i64, kind: JobKind) -> i64 {
    tokio::time::sleep(Duration::from_millis(2)).await;
    queue
        .enqueue(NewJob {
            project_id,
            kind,
            payload: None,
        })
        .await
        .expect("入队")
        .id
}

async fn job_status(db: &sea_orm::DatabaseConnection, job_id: i64) -> JobStatus {
    JobEntity::find_by_id(job_id)
        .one(db)
        .await
        .expect("查 job")
        .expect("job 存在")
        .status
}

/// 同项目有 claimed job → 该项目 pending 候选被跳过（留 pending 下轮再试）
#[tokio::test]
async fn claim_skips_project_with_claimed_job() {
    let Some(db) = connect_test_db().await else { return };
    let queue = PgJobQueue::new(db.clone());
    let p = crate::shared::models::base::next_id();
    let j1 = enqueue(&queue, p, JobKind::Start).await;
    let j2 = enqueue(&queue, p, JobKind::Summarize).await;

    let first = queue.claim().await.expect("claim").expect("有 job");
    assert_eq!(first.id, j1, "FIFO 取首个");

    // 同项目第二个 job：互斥跳过 → claim 返回 None，job 留 pending
    let none = queue.claim().await.expect("claim");
    assert!(none.is_none(), "同项目有 claimed job 时不得 claim");
    assert_eq!(job_status(&db, j2).await, JobStatus::Pending);

    // complete 后互斥解除，j2 可被消费
    queue.complete(j1).await.expect("complete");
    let second = queue.claim().await.expect("claim").expect("互斥解除后可 claim");
    assert_eq!(second.id, j2);
}

/// 跨项目不受影响：项目 A 有 claimed job，项目 B 的 pending 正常消费
#[tokio::test]
async fn claim_across_projects_unaffected() {
    let Some(db) = connect_test_db().await else { return };
    let queue = PgJobQueue::new(db.clone());
    let pa = crate::shared::models::base::next_id();
    let pb = crate::shared::models::base::next_id();
    let ja = enqueue(&queue, pa, JobKind::Start).await;
    let jb = enqueue(&queue, pb, JobKind::Start).await;

    let first = queue.claim().await.expect("claim").expect("有 job");
    assert_eq!(first.id, ja);
    let second = queue.claim().await.expect("claim").expect("跨项目可 claim");
    assert_eq!(second.id, jb, "项目 B 不受项目 A claimed 互斥影响");
}

/// reclaim_stale 解除互斥：claimed 超时回收后，同项目 pending 可再次 claim
#[tokio::test]
async fn reclaim_stale_releases_mutex() {
    let Some(db) = connect_test_db().await else { return };
    let queue = PgJobQueue::new(db.clone());
    let p = crate::shared::models::base::next_id();
    let j1 = enqueue(&queue, p, JobKind::Start).await;
    let j2 = enqueue(&queue, p, JobKind::Summarize).await;
    let claimed = queue.claim().await.expect("claim").expect("有 job");
    assert_eq!(claimed.id, j1);

    // 未超时：回收 0 个，互斥仍在
    let reclaimed = queue.reclaim_stale(5 * 60_000).await.expect("reclaim");
    assert_eq!(reclaimed, 0);
    assert!(queue.claim().await.expect("claim").is_none(), "互斥仍生效");

    // 超时回收（claim 后固化等待 2ms，保证 claimed_at 与 now-1ms 阈值跨毫秒——
    // 毫秒时间戳分辨率下不等待会与 cutoff 同毫秒碰撞，偶发 0 回收）
    tokio::time::sleep(Duration::from_millis(2)).await;
    let reclaimed = queue.reclaim_stale(1).await.expect("reclaim");
    assert_eq!(reclaimed, 1, "claimed 超过 1ms 视为 stale");
    // 互斥解除后可 claim；FIFO 下回收的 j1（更早 created_at）先被取走
    let second = queue.claim().await.expect("claim").expect("互斥解除后可 claim");
    assert_eq!(second.id, j1);
    // j2 在 j1 complete 后可消费
    queue.complete(j1).await.expect("complete");
    let third = queue.claim().await.expect("claim").expect("j2 可消费");
    assert_eq!(third.id, j2);
}
