//! loop_engine_resume：Waiting 态带决策重放 / 无决策返回 Suspended（DB 场景，与内存版互补）
//! （FDE_TEST_DATABASE_URL 活体库）

use std::sync::Arc;

use crate::agent::loop_engine::{Decision, LoopEngine, LoopOutcome};
use crate::agent::session::{Session, SessionConfig};
use crate::agent::store::{CheckpointDelta, RunStore};
use crate::shared::schema::chat::{ContentBlock, Message, MessageRole};
use crate::test::common::{MockProvider, connect_test_db, step_text};

#[tokio::test]
async fn waiting_with_decisions_replays_and_completes() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws_root = std::env::temp_dir().join(format!("fde-loop-resume-{}", std::process::id()));
    let project_id = 993_001;

    // 构造 waiting checkpoint：assistant(tool_use ask_user) 已落库
    let store = RunStore::new(&db, project_id, 2).await.expect("创建 run");
    let assistant = Message {
        role: MessageRole::Assistant,
        content: vec![ContentBlock::tool_use(
            "call-9",
            "ask_user",
            serde_json::json!({}),
        )],
        batch: Some(2),
        turn: Some(1),
    };
    store
        .checkpoint(&CheckpointDelta {
            messages: vec![(assistant, Some(2), Some(1))],
            tool_executions: vec![],
            status: "waiting",
            batch: 2,
            turn: 1,
            total_turns: 5,
            cost_cny: 0.02,
            state: Some(serde_json::json!({"suspendedCalls": [
                {"toolUseId": "call-9", "toolName": "ask_user", "args": {}}
            ]})),
        })
        .await
        .expect("waiting checkpoint");

    // Resume：带决策 → 重放 → completed
    let provider = Arc::new(MockProvider::new(vec![step_text("收到答复")]));
    let store2 = RunStore::bind(&db, project_id, store.run_id());
    let mut session = Session::new(
        project_id,
        SessionConfig {
            system_prompt: "测试".to_string(),
            workspace_root: ws_root.clone(),
            max_turns: 5,
            max_cost_cny: 1.0,
        },
        2,
    );
    let engine = LoopEngine::new(
        provider,
        crate::agent::tools::ToolRegistry::v1(),
        Some(store2),
    )
    .with_decisions(vec![Decision {
        tool_use_id: "call-9".to_string(),
        value: Some("每月盘点".to_string()),
    }]);
    let outcome = engine.run(&mut session, "").await.expect("续跑");
    assert!(matches!(outcome, LoopOutcome::Completed { .. }));

    // 重放的答案成为 tool result 消息
    let tool_msg = session
        .history
        .iter()
        .find(|m| m.role == MessageRole::Tool)
        .expect("应有重放的 tool 消息");
    assert!(
        tool_msg.content.iter().any(
            |b| matches!(b, ContentBlock::ToolResult { content, .. } if content == "每月盘点")
        ),
        "答案应重放为工具结果"
    );

    std::fs::remove_dir_all(&ws_root).ok();
}
