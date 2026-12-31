//! runner_start：Start job 全链路（mock provider）→ completed checkpoint + 收口事件/状态
//! （FDE_TEST_DATABASE_URL 活体库）

use std::sync::Arc;

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter};
use serde_json::json;

use crate::shared::models::agent_run::{self, Column};
use crate::shared::models::chat_message;
use crate::shared::queue::JobQueue;
use crate::test::common::{MockProvider, MockQueue, connect_test_db, step_text};
use crate::worker::runner::{WorkerDeps, run_one};

#[tokio::test]
async fn start_job_runs_to_completed_checkpoint() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws_root = std::env::temp_dir().join(format!("fde-runner-start-{}", std::process::id()));
    let project_id = 994_001;

    // 建项目行（外键语义上无强约束，但保持数据一致性）
    let now = crate::shared::models::base::now_millis();
    crate::shared::models::project::ActiveModel {
        id: sea_orm::Set(project_id),
        name: sea_orm::Set("runner 测试".to_string()),
        description: sea_orm::Set(String::new()),
        created_at: sea_orm::Set(now),
        updated_at: sea_orm::Set(now),
        mode: sea_orm::Set(crate::shared::interview_domain::MODE_QUESTIONNAIRE.to_string()),
        speaker_map: sea_orm::Set(None),
        deleted_at: sea_orm::Set(None),
    }
    .insert(&*db)
    .await
    .expect("建项目");

    let queue = Arc::new(MockQueue::new());
    let job = queue
        .enqueue(crate::shared::queue::NewJob {
            project_id,
            kind: crate::shared::models::agent_run_job::JobKind::Start,
            payload: Some(json!({ "content": "我要进销存", "batch": 1 })),
        })
        .await
        .expect("入队");

    // gateway 语义：用户消息先落库（run 行尚不存在 → run_id=None，batch=1）
    crate::shared::models::chat_message::ActiveModel {
        id: sea_orm::Set(crate::shared::models::base::next_id()),
        project_id: sea_orm::Set(project_id),
        role: sea_orm::Set(chat_message::MessageRole::User),
        content: sea_orm::Set(json!([{ "type": "text", "text": "我要进销存" }])),
        run_id: sea_orm::Set(None),
        batch: sea_orm::Set(Some(1)),
        turn: sea_orm::Set(None),
        created_at: sea_orm::Set(now),
    }
    .insert(&*db)
    .await
    .expect("落用户消息");

    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let llm = crate::test::common::test_resolver(
        &db,
        Arc::new(MockProvider::new(vec![step_text("好的，我来帮您整理需求")])),
    )
    .await;
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg,
        llm,
    };

    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    // job 收口：complete
    assert!(queue.completed().contains(&job.id), "job 应标记完成");
    assert!(queue.failed().is_empty());

    // run 行：completed + batch/turn 正确
    let run = agent_run::Entity::find()
        .filter(Column::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run.status, "completed");
    assert_eq!(run.batch, 1);
    assert_eq!(run.turn, 1);
    let summary = run.summary.expect("completed 应有 summary");
    assert_eq!(
        summary, "好的，我来帮您整理需求",
        "summary 应为收口回复文本"
    );

    // 消息落库：用户消息 run_id 被回填，assistant 消息归属该 run
    let mut msgs = chat_message::Entity::find()
        .filter(chat_message::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查询消息");
    msgs.sort_by_key(|m| m.created_at);
    assert_eq!(msgs.len(), 2);
    let user = msgs
        .iter()
        .find(|m| m.role == chat_message::MessageRole::User)
        .expect("用户消息应存在");
    assert_eq!(user.run_id, Some(run.id), "用户消息 run_id 应被回填");
    assert_eq!(user.batch, Some(1));
    let assistant = msgs
        .iter()
        .find(|m| m.role == chat_message::MessageRole::Assistant)
        .expect("assistant 消息应存在");
    assert_eq!(assistant.run_id, Some(run.id));
    assert_eq!(assistant.batch, Some(1));

    std::fs::remove_dir_all(&ws_root).ok();
}

#[tokio::test]
async fn start_job_with_ask_user_completes_job_as_suspended() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws_root = std::env::temp_dir().join(format!("fde-runner-susp-{}", std::process::id()));
    let project_id = 994_002;

    let queue = Arc::new(MockQueue::new());
    let job = queue
        .enqueue(crate::shared::queue::NewJob {
            project_id,
            kind: crate::shared::models::agent_run_job::JobKind::Start,
            payload: Some(json!({ "content": "帮我做进销存", "batch": 1 })),
        })
        .await
        .expect("入队");

    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let llm = crate::test::common::test_resolver(
        &db,
        Arc::new(MockProvider::new(
            vec![crate::test::common::step_ask_user()],
        )),
    )
    .await;
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg,
        llm,
    };

    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    // 挂起是正常收口：job 正常完成（不失败）
    assert!(queue.completed().contains(&job.id), "挂起 job 应正常收口");
    assert!(queue.failed().is_empty());

    // run 行：waiting + state.suspendedCalls
    let run = agent_run::Entity::find()
        .filter(Column::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run.status, "waiting");
    let state = run.state.expect("waiting 应有 state");
    assert!(
        state.to_string().contains("call-1"),
        "state 应含挂起调用: {state}"
    );

    std::fs::remove_dir_all(&ws_root).ok();
}
