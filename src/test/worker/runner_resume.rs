//! runner_resume：Resume job → 消费挂起决策 → 续跑到完成
//! （FDE_TEST_DATABASE_URL 活体库）

use std::sync::Arc;

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::shared::models::agent_run::ActiveModel as RunActive;
use crate::shared::models::base::now_millis;
use crate::shared::queue::JobQueue;
use crate::test::common::{MockProvider, MockQueue, connect_test_db, step_text};
use crate::worker::runner::{WorkerDeps, run_one};

#[tokio::test]
async fn resume_job_consumes_decisions_and_finishes() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws_root = std::env::temp_dir().join(format!("fde-runner-resume-{}", std::process::id()));
    let project_id = 995_001;

    // 预置 waiting run + assistant(tool_use) 消息（模拟第一轮挂起后的库态）
    let now = now_millis();
    let run_id = crate::shared::models::base::next_id();
    RunActive {
        id: Set(run_id),
        project_id: Set(project_id),
        status: Set("waiting".to_string()),
        batch: Set(1),
        turn: Set(1),
        total_turns: Set(24),
        cost_cny: Set(0.01),
        state: Set(Some(json!({"suspendedCalls": [
            {"toolUseId": "call-1", "toolName": "ask_user", "args": {"questions": [{"text": "用户是谁？"}]}}
        ]}))),
        summary: Set(None),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("预置 run");
    crate::shared::models::chat_message::ActiveModel {
        id: Set(crate::shared::models::base::next_id()),
        project_id: Set(project_id),
        role: Set(crate::shared::models::chat_message::MessageRole::Assistant),
        content: Set(json!([
            {"type": "tool_use", "id": "call-1", "name": "ask_user", "input": {}}
        ])),
        run_id: Set(Some(run_id)),
        batch: Set(Some(1)),
        turn: Set(Some(1)),
        created_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("预置 assistant 消息");

    // Resume job：decisions 携带答案
    let queue = Arc::new(MockQueue::new());
    let job = queue
        .enqueue(crate::shared::queue::NewJob {
            project_id,
            kind: crate::shared::models::agent_run_job::JobKind::Resume,
            payload: Some(json!({
                "decisions": [{"toolUseId": "call-1", "value": "外部客户"}]
            })),
        })
        .await
        .expect("入队");

    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let llm = crate::test::common::test_resolver(
        &db,
        Arc::new(MockProvider::new(vec![step_text("好的，已按外部客户整理")])),
    )
    .await;
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg,
        llm,
    };
    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    // 收口
    assert!(queue.completed().contains(&job.id));
    let run = crate::shared::models::agent_run::Entity::find_by_id(run_id)
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run.status, "completed");
    assert_eq!(run.turn, 2, "续跑坐标累计");
    assert!(run.cost_cny >= 0.01, "成本累计不回退");

    // 重放的决策答案落为 tool 消息
    let msgs = crate::shared::models::chat_message::Entity::find()
        .filter(crate::shared::models::chat_message::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查询消息");
    let has_answer = msgs.iter().any(|m| {
        m.role == crate::shared::models::chat_message::MessageRole::Tool
            && m.content.to_string().contains("外部客户")
    });
    assert!(has_answer, "决策答案应重放落库: {msgs:?}");

    std::fs::remove_dir_all(&ws_root).ok();
}
