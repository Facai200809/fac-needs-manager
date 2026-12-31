//! loop_engine_suspend：ask_user → waiting checkpoint 落库 → 恢复续跑 → completed
//! （FDE_TEST_DATABASE_URL 活体库）

use std::sync::Arc;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::agent::loop_engine::{Decision, LoopEngine, LoopOutcome};
use crate::agent::session::{Session, SessionConfig};
use crate::agent::store::RunStore;
use crate::shared::models::agent_run::{self, Column};
use crate::test::common::{MockProvider, connect_test_db, step_ask_user, step_text};

fn session_cfg(ws_root: std::path::PathBuf) -> SessionConfig {
    SessionConfig {
        system_prompt: "测试系统提示".to_string(),
        workspace_root: ws_root,
        max_turns: 5,
        max_cost_cny: 1.0,
    }
}

#[tokio::test]
async fn suspend_persists_waiting_checkpoint_and_resumes() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws_root = std::env::temp_dir().join(format!("fde-loop-suspend-{}", std::process::id()));

    let provider = Arc::new(MockProvider::new(vec![
        step_ask_user(),
        step_text("明白了，整理需求中"),
    ]));
    let project_id = 991_001;

    // ── 第一轮：新 run → ask_user → Suspended ──
    let store = RunStore::new(&db, project_id, 3).await.expect("创建 run");
    let mut session = Session::new(project_id, session_cfg(ws_root.clone()), 3);
    let engine = LoopEngine::new(
        provider.clone(),
        crate::agent::tools::ToolRegistry::v1(),
        Some(store.clone()),
    )
    .with_text_sink(Arc::new(|_, _| {}));
    let first = engine
        .run(&mut session, "我要进销存")
        .await
        .expect("第一轮");
    assert!(matches!(first, LoopOutcome::Suspended { .. }));

    // waiting checkpoint 已落库：run 行 + assistant(tool_use) 消息
    let run = agent_run::Entity::find()
        .filter(Column::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run.status, "waiting");
    assert_eq!(run.batch, 3);
    assert_eq!(run.turn, 1, "挂起前推理了一轮");
    let run_state = run.state.expect("waiting 态应有 state");
    assert!(
        run_state.to_string().contains("call-1"),
        "state 应含挂起调用: {run_state}"
    );

    let msgs = crate::shared::models::chat_message::Entity::find()
        .filter(crate::shared::models::chat_message::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查询消息");
    assert_eq!(msgs.len(), 1, "只落 assistant 消息（挂起工具结果不落库）");
    assert_eq!(
        msgs[0].role,
        crate::shared::models::chat_message::MessageRole::Assistant
    );
    assert_eq!(msgs[0].run_id, Some(run.id));
    assert_eq!(msgs[0].batch, Some(3));

    // checkpoint 可恢复且坐标不归零（恢复走 bind 语义——新 RunStore 的 is_new 标记返回 None）
    let store2 = RunStore::bind(&db, project_id, run.id);
    let restore = store2
        .load_checkpoint()
        .await
        .expect("加载 checkpoint")
        .expect("应可恢复");
    assert_eq!(restore.status, "waiting");
    assert_eq!(restore.batch, 3);
    assert_eq!(restore.turn, 1);
    assert_eq!(restore.messages.len(), 1);

    // ── 第二轮：Resume（bind 既有 run）+ 决策 → completed ──
    let store2 = RunStore::bind(&db, project_id, run.id);
    let mut session2 = Session::new(project_id, session_cfg(ws_root.clone()), run.batch);
    let engine = LoopEngine::new(
        provider.clone(),
        crate::agent::tools::ToolRegistry::v1(),
        Some(store2),
    )
    .with_decisions(vec![Decision {
        tool_use_id: "call-1".to_string(),
        value: Some("外部客户".to_string()),
    }]);
    let second = engine.run(&mut session2, "").await.expect("第二轮");
    match second {
        LoopOutcome::Completed { text } => assert_eq!(text, "明白了，整理需求中"),
        other => panic!("应完成，实际 {other:?}"),
    }
    assert_eq!(provider.calls(), 2);

    // 收口落库：completed + 2 轮消息（assistant/tool_use + 重放 tool result + 收口 assistant）
    let run2 = agent_run::Entity::find_by_id(run.id)
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run2.status, "completed");
    assert_eq!(run2.turn, 2, "坐标续跑不归零");
    assert!(run2.cost_cny > 0.0, "成本应累计");

    let msgs2 = crate::shared::models::chat_message::Entity::find()
        .filter(crate::shared::models::chat_message::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("复查消息");
    // 第一轮 1 条 assistant + 第二轮 重放 tool result + 收口 assistant = 3
    assert_eq!(msgs2.len(), 3, "Resume 后消息应累计落库: {}", msgs2.len());
    let tool_msgs: Vec<_> = msgs2
        .iter()
        .filter(|m| m.role == crate::shared::models::chat_message::MessageRole::Tool)
        .collect();
    assert_eq!(tool_msgs.len(), 1, "重放的 tool result 应落库");

    std::fs::remove_dir_all(&ws_root).ok();
}
