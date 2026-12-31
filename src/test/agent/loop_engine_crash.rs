//! loop_engine_crash：模拟中断 → 重启后从 checkpoint 恢复，budget/坐标不归零
//! （FDE_TEST_DATABASE_URL 活体库）

use std::sync::Arc;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::json;

use crate::agent::loop_engine::{LoopEngine, LoopOutcome};
use crate::agent::session::{Session, SessionConfig};
use crate::agent::store::{CheckpointDelta, RunStore, ToolExecRecord};
use crate::shared::models::agent_run::Column;
use crate::shared::schema::chat::{ContentBlock, Message, MessageRole};
use crate::test::common::{MockProvider, connect_test_db, step_text};

#[tokio::test]
async fn restart_restores_coordinates_and_budget() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws_root = std::env::temp_dir().join(format!("fde-loop-crash-{}", std::process::id()));
    let project_id = 992_001;

    // ── "崩溃前"：run 已跑 1 轮并落 running checkpoint ──
    let store = RunStore::new(&db, project_id, 5).await.expect("创建 run");
    let crashed_assistant = Message {
        role: MessageRole::Assistant,
        content: vec![ContentBlock::text("已分析附件")],
        batch: Some(5),
        turn: Some(1),
    };
    store
        .checkpoint(&CheckpointDelta {
            messages: vec![(crashed_assistant, Some(5), Some(1))],
            tool_executions: vec![ToolExecRecord {
                tool_use_id: "t-1".to_string(),
                tool_name: "workspace_files".to_string(),
                is_error: false,
                created_at: 0,
            }],
            status: "running",
            batch: 5,
            turn: 1,
            total_turns: 5,
            cost_cny: 0.05,
            state: Some(json!([{"toolUseId": "t-1", "toolName": "workspace_files", "args": {}}])),
        })
        .await
        .expect("崩溃前 checkpoint");

    // ── "重启"：bind 既有 run + 空输入 → 从 checkpoint 续跑 ──
    let provider = Arc::new(MockProvider::new(vec![step_text("继续整理")]));
    let store2 = RunStore::bind(&db, project_id, store.run_id());
    let mut session = Session::new(
        project_id,
        SessionConfig {
            system_prompt: "测试系统提示".to_string(),
            workspace_root: ws_root.clone(),
            max_turns: 5,
            max_cost_cny: 1.0,
        },
        5, // 恢复时不归零：以 restore 为准
    );
    let engine = LoopEngine::new(
        provider,
        crate::agent::tools::ToolRegistry::v1(),
        Some(store2),
    );
    let outcome = engine.run(&mut session, "").await.expect("续跑");
    assert!(
        matches!(outcome, LoopOutcome::Completed { .. }),
        "应续跑完成"
    );

    // 坐标与预算不归零：batch 保持 5，turn = 1（恢复）+ 1（续跑），成本累计
    assert_eq!(session.start_batch, 5, "batch 不应归零");
    assert_eq!(session.budget.turns_used, 2, "turn 应续计");
    assert!(session.budget.cost_used >= 0.05, "成本应从 checkpoint 累计");

    // run 行收口
    let run = crate::shared::models::agent_run::Entity::find()
        .filter(Column::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run.status, "completed");
    assert_eq!(run.batch, 5);
    assert_eq!(run.turn, 2);

    // 历史包含崩溃前的 assistant 消息（恢复不丢消息）
    let restored = session
        .history
        .iter()
        .any(|m| m.role == MessageRole::Assistant && m.text().contains("已分析附件"));
    assert!(restored, "崩溃前的 assistant 消息应被恢复进历史");

    std::fs::remove_dir_all(&ws_root).ok();
}
