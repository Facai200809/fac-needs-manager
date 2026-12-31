//! ask_user_flow：ask_user → waiting → 恢复时答案重放为工具结果（纯内存，无 store）

use std::sync::Arc;

use serde_json::json;

use crate::agent::loop_engine::{Decision, LoopEngine, LoopOutcome};
use crate::agent::session::{RunStatus, Session, SessionConfig};
use crate::agent::store::CheckpointRestore;
use crate::shared::schema::chat::{ContentBlock, MessageRole};
use crate::test::common::{MockProvider, step_ask_user, step_text};

fn session_cfg() -> SessionConfig {
    SessionConfig {
        system_prompt: "测试系统提示".to_string(),
        workspace_root: std::env::temp_dir(),
        max_turns: 5,
        max_cost_cny: 1.0,
    }
}

#[tokio::test]
async fn ask_user_suspends_run() {
    let provider = Arc::new(MockProvider::new(vec![step_ask_user()]));
    let mut session = Session::new(1, session_cfg(), 1);
    let engine = LoopEngine::new(
        provider.clone() as Arc<dyn crate::agent::provider::LlmProvider>,
        crate::agent::tools::ToolRegistry::v1(),
        None,
    );

    let outcome = engine
        .run(&mut session, "我要进销存")
        .await
        .expect("run 应成功");
    match outcome {
        LoopOutcome::Suspended {
            suspended_calls, ..
        } => {
            assert_eq!(suspended_calls.len(), 1);
            assert_eq!(suspended_calls[0].tool_name, "ask_user");
            assert_eq!(suspended_calls[0].tool_use_id, "call-1");
        }
        other => panic!("应挂起，实际 {other:?}"),
    }
    assert_eq!(session.run_status, RunStatus::Waiting);
    assert_eq!(provider.calls(), 1);
}

#[tokio::test]
async fn resume_with_decision_replays_tool_result() {
    // 第一轮：挂起
    let provider = Arc::new(MockProvider::new(vec![
        step_ask_user(),
        step_text("好的，开始整理"),
    ]));
    let mut session = Session::new(1, session_cfg(), 1);
    let engine = LoopEngine::new(
        provider.clone(),
        crate::agent::tools::ToolRegistry::v1(),
        None,
    );
    let first = engine
        .run(&mut session, "我要进销存")
        .await
        .expect("第一轮");
    assert!(matches!(first, LoopOutcome::Suspended { .. }));

    // 模拟恢复 checkpoint：waiting + assistant(tool_use) 已在历史（batch 非空消息）
    let suspended =
        json!({"suspendedCalls": [{"toolUseId": "call-1", "toolName": "ask_user", "args": {}}]});
    session.restored = Some(CheckpointRestore {
        status: "waiting".to_string(),
        batch: 1,
        turn: 1,
        total_turns: 5,
        cost_cny: 0.0,
        state: Some(suspended.clone()),
        messages: vec![crate::shared::schema::chat::Message {
            role: MessageRole::Assistant,
            content: vec![ContentBlock::tool_use(
                "call-1",
                "ask_user",
                json!({"questions": [{"text": "系统的主要用户是谁？"}]}),
            )],
            batch: Some(1),
            turn: Some(1),
        }], // checkpoint 恢复的历史（含 tool_use 块，与重放的 tool_result 配对）
    });
    // consume_and_replay 需要从 suspended_calls 取 tool_use_id
    session.suspended_calls =
        serde_json::from_value(suspended.get("suspendedCalls").cloned().expect("挂起数组"))
            .expect("解析挂起");

    // 第二轮：带决策续跑（引擎仅注入决策；restored 已手动置位跳过加载）
    let engine = LoopEngine::new(
        provider.clone(),
        crate::agent::tools::ToolRegistry::v1(),
        None,
    )
    .with_decisions(vec![Decision {
        tool_use_id: "call-1".to_string(),
        value: Some("外部客户".to_string()),
    }]);
    let outcome = engine.run(&mut session, "").await.expect("第二轮");

    match outcome {
        LoopOutcome::Completed { text } => assert_eq!(text, "好的，开始整理"),
        other => panic!("应完成，实际 {other:?}"),
    }

    // 答案作为 tool result 进入历史
    let tool_msg = session
        .history
        .iter()
        .find(|m| m.role == MessageRole::Tool)
        .expect("应有 tool 消息");
    let answer = tool_msg
        .content
        .iter()
        .find_map(|b| match b {
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                ..
            } if tool_use_id == "call-1" => Some(content.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("应有 call-1 结果，实际 tool 消息: {:?}", tool_msg.content));
    assert_eq!(answer, "外部客户");
    assert_eq!(provider.calls(), 2);
}

#[tokio::test]
async fn resume_without_decisions_returns_suspended() {
    let provider = Arc::new(MockProvider::new(vec![step_ask_user()]));
    let mut session = Session::new(1, session_cfg(), 1);
    session.restored = Some(CheckpointRestore {
        status: "waiting".to_string(),
        batch: 1,
        turn: 1,
        total_turns: 5,
        cost_cny: 0.0,
        state: Some(json!([{"toolUseId": "call-1", "toolName": "ask_user", "args": {}}])),
        messages: vec![],
    });

    let engine = LoopEngine::new(
        provider.clone() as Arc<dyn crate::agent::provider::LlmProvider>,
        crate::agent::tools::ToolRegistry::v1(),
        None,
    );
    let outcome = engine.run(&mut session, "").await.expect("run");
    assert!(
        matches!(outcome, LoopOutcome::Suspended { .. }),
        "无决策应保持挂起"
    );
    assert_eq!(provider.calls(), 0, "无决策不应触发推理");
}
