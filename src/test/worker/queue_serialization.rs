//! queue_serialization：claim 同项目互斥（ADR-017 决策 6，run 串行的唯一闸口）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: src::shared::queue::PgJobQueue::claim

use std::time::Duration;

use sea_orm::EntityTrait;

use crate::shared::models::agent_run_job::{
    ActiveModel as JobActive, Entity as JobEntity, JobKind, JobStatus,
};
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
    let Some(db) = connect_test_db().await else {
        return;
    };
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
    queue
        .complete(j1, first.claimed_at)
        .await
        .expect("complete");
    let second = queue
        .claim()
        .await
        .expect("claim")
        .expect("互斥解除后可 claim");
    assert_eq!(second.id, j2);
}

/// 跨项目不受影响：项目 A 有 claimed job，项目 B 的 pending 正常消费
#[tokio::test]
async fn claim_across_projects_unaffected() {
    let Some(db) = connect_test_db().await else {
        return;
    };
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
    let Some(db) = connect_test_db().await else {
        return;
    };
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
    let second = queue
        .claim()
        .await
        .expect("claim")
        .expect("互斥解除后可 claim");
    assert_eq!(second.id, j1);
    // j2 在 j1 complete 后可消费
    queue
        .complete(j1, second.claimed_at)
        .await
        .expect("complete");
    let third = queue.claim().await.expect("claim").expect("j2 可消费");
    assert_eq!(third.id, j2);
}

/// reclaim 判活（2026-12-30 事故修复）：同项目 run 近期有 persist（updated_at 新鲜）
/// 时，claimed job 即使超过 claimed_at 阈值也不回收——修复"无心跳长 run 被误判
/// 僵尸回收 → 同项目并发重复 run"。run 停更（worker 崩溃）后照常回收
#[tokio::test]
async fn reclaim_skips_project_with_live_run() {
    use crate::shared::models::agent_run::{ActiveModel as RunActive, Entity as RunEntity};
    use crate::shared::models::base::now_millis;
    use sea_orm::{ActiveModelTrait, ActiveValue::Set};

    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = PgJobQueue::new(db.clone());
    let p = crate::shared::models::base::next_id();
    let j1 = enqueue(&queue, p, JobKind::Start).await;
    let claimed = queue.claim().await.expect("claim").expect("有 job");
    assert_eq!(claimed.id, j1);

    // 种一条 running run，updated_at = 现在（每轮 persist 都会刷新，即"活着"）
    let run_id = crate::shared::models::base::next_id();
    let run = RunActive {
        id: Set(run_id),
        project_id: Set(p),
        status: Set("running".to_string()),
        batch: Set(0),
        turn: Set(0),
        total_turns: Set(1000),
        cost_cny: Set(0.0),
        updated_at: Set(now_millis()),
        ..Default::default()
    };
    RunEntity::insert(run).exec(&*db).await.expect("种 run");

    // 把 claimed_at 拨旧 20s（制造"超过阈值"前提），run.updated_at 保持新鲜
    let backdated = JobActive {
        id: Set(j1),
        claimed_at: Set(Some(now_millis() - 20_000)),
        ..Default::default()
    };
    backdated.update(&*db).await.expect("拨旧 claimed_at");

    // claim 超阈值，但 run 活跃 → 不回收
    let reclaimed = queue.reclaim_stale(10_000).await.expect("reclaim");
    assert_eq!(reclaimed, 0, "run 活跃时不得回收 claimed job");
    assert_eq!(job_status(&db, j1).await, JobStatus::Claimed);

    // run 停更（updated_at 拨回 20s 前）→ 恢复崩溃恢复语义，照常回收
    let old = RunActive {
        id: Set(run_id),
        updated_at: Set(now_millis() - 20_000),
        ..Default::default()
    };
    old.update(&*db).await.expect("拨旧 run updated_at");
    let reclaimed = queue.reclaim_stale(10_000).await.expect("reclaim");
    assert_eq!(reclaimed, 1, "run 停更后照常回收");
    assert_eq!(job_status(&db, j1).await, JobStatus::Pending);
}

/// fencing（2026-12-30 事故修复）：complete/fail 按 claim 时的 claimed_at 校验，
/// 旧 claim 的孤儿任务收口时命中不了已被重新 claim 的行；token 在 terminal 时
/// 一次性失效，terminal 后同 token 的再次收口也不可能改状态
#[tokio::test]
async fn complete_fail_are_fenced_by_claimed_at() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = PgJobQueue::new(db.clone());
    let p = crate::shared::models::base::next_id();
    let j1 = enqueue(&queue, p, JobKind::Start).await;
    let claimed = queue.claim().await.expect("claim").expect("有 job");
    let token = claimed.claimed_at.expect("claim 后 claimed_at 在场");

    // 错 token（模拟旧 claim 孤儿）→ no-op
    queue
        .complete(j1, Some(token + 999))
        .await
        .expect("complete");
    assert_eq!(
        job_status(&db, j1).await,
        JobStatus::Claimed,
        "错 token 不得改状态"
    );

    // 对 token → completed，且 claimed_at 清空（token 失效）
    queue.complete(j1, Some(token)).await.expect("complete");
    assert_eq!(job_status(&db, j1).await, JobStatus::Completed);

    // terminal 后同 token 的 fail → no-op，状态不被改写
    queue.fail(j1, Some(token), "不应生效").await.expect("fail");
    assert_eq!(
        job_status(&db, j1).await,
        JobStatus::Completed,
        "terminal 后不可再改写"
    );
}
