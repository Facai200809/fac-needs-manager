//! queue_claim：SKIP LOCKED 并发不重复 + 同项目互斥（ADR-017 决策 6，run 串行唯一闸口）

use std::sync::Arc;

use serde_json::json;
use tokio::sync::Barrier;

use crate::shared::models::agent_run_job::JobKind;
use crate::shared::queue::{NewJob, pg_queue};
use crate::test::common::connect_test_db;

#[tokio::test]
async fn concurrent_claim_no_duplicates() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = pg_queue(db.clone());

    // 入队 3 个同项目 job
    let mut ids = Vec::new();
    for i in 0..3 {
        let job = queue
            .enqueue(NewJob {
                project_id: 990_001,
                kind: JobKind::Start,
                payload: Some(json!({ "content": format!("任务{i}"), "batch": 1 })),
            })
            .await
            .expect("入队");
        ids.push(job.id);
    }

    // 6 协程并发抢：同项目互斥（ADR-017 决策 6）→ 恰好 1 个 job 被抢走且无重复
    let barrier = Arc::new(Barrier::new(6));
    let mut handles = Vec::new();
    for _ in 0..6 {
        let q = queue.clone();
        let b = barrier.clone();
        handles.push(tokio::spawn(async move {
            b.wait().await;
            q.claim().await.expect("claim")
        }));
    }
    let mut claimed = Vec::new();
    for h in handles {
        if let Some(job) = h.await.expect("claim 任务") {
            claimed.push((job.id, job.claimed_at));
        }
    }
    claimed.sort();
    claimed.dedup();
    assert_eq!(
        claimed.len(),
        1,
        "同项目互斥：并发 claim 只允许 1 个: {claimed:?}"
    );
    assert!(ids.contains(&claimed[0].0), "抢到的是入队的 job");

    // complete 后互斥解除 → FIFO 取下一个
    let (c1, t1) = claimed[0];
    queue.complete(c1, t1).await.expect("complete");
    let second = queue
        .claim()
        .await
        .expect("claim")
        .expect("互斥解除后可 claim");
    assert_eq!(second.id, ids[1], "FIFO 取下一个");
    queue
        .complete(ids[1], second.claimed_at)
        .await
        .expect("complete");
    let third = queue.claim().await.expect("claim").expect("第三个可 claim");
    assert_eq!(third.id, ids[2]);
    queue
        .complete(ids[2], third.claimed_at)
        .await
        .expect("complete");

    // 全部收口后应无 pending
    assert!(
        queue.claim().await.expect("claim").is_none(),
        "pending 应已抢完"
    );
}

/// fail 收口同样解除互斥：claimed → failed 后同项目可继续消费
#[tokio::test]
async fn fail_releases_project_mutex() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let queue = pg_queue(db.clone());
    let j1 = queue
        .enqueue(NewJob {
            project_id: 990_002,
            kind: JobKind::Start,
            payload: None,
        })
        .await
        .expect("入队")
        .id;
    let j2 = queue
        .enqueue(NewJob {
            project_id: 990_002,
            kind: JobKind::Summarize,
            payload: None,
        })
        .await
        .expect("入队")
        .id;

    let first = queue.claim().await.expect("claim").expect("有 job");
    assert_eq!(first.id, j1);
    assert!(queue.claim().await.expect("claim").is_none(), "互斥生效");

    queue
        .fail(j1, first.claimed_at, "测试失败原因")
        .await
        .expect("fail");
    let second = queue
        .claim()
        .await
        .expect("claim")
        .expect("fail 后互斥解除");
    assert_eq!(second.id, j2);
}
