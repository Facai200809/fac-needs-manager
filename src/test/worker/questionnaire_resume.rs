//! questionnaire_resume：问卷机制下的 HITL 中断恢复四路径
//! （FDE_TEST_DATABASE_URL 活体库，test-rule §3）
//!
//! 覆盖目标: src::worker::runner（挂起出卷时序 / 崩溃重试幂等 / Resume 答案注入 / 二次核对 fail-fast）
//!
//! 四路径映射：
//! 1. 挂起 → checkpoint 落库 → 问卷出卷（complete 前时序）
//! 2. 崩溃重启（complete 前）→ job 重试 → 幂等重出卷不重复
//! 3. 恢复续跑 → tool_result 注入全部答案（零丢失，G6）
//! 4. 收口 → 问卷不动（ADR-010 独立生命周期，collecting 轮等待作答）

use std::sync::Arc;

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::shared::models::agent_run::Column as RunColumn;
use crate::shared::models::agent_run_job::JobKind;
use crate::shared::models::questionnaire_item::{Column as ItemColumn, Entity as ItemEntity};
use crate::shared::models::questionnaire_round::RoundPurpose;
use crate::shared::models::questionnaire_round::{
    Column as RoundColumn, Entity as RoundEntity, RoundStatus,
};
use crate::shared::queue::{JobQueue, NewJob};
use crate::test::common::{MockProvider, MockQueue, connect_test_db, step_ask_user, step_text};
use crate::worker::questionnaire::{
    QuestionDraft, SuspendContext, SuspendSnapshot, ensure_rounds_on_suspend,
};
use crate::worker::runner::{WorkerDeps, run_one};

/// 装配测试 worker 依赖
async fn deps(
    db: &sea_orm::DatabaseConnection,
    queue: &Arc<MockQueue>,
    provider: Arc<MockProvider>,
) -> WorkerDeps {
    WorkerDeps {
        db: db.clone(),
        queue: queue.clone() as Arc<dyn JobQueue>,
        cfg: crate::test::common::test_cfg(
            std::env::temp_dir().join(format!("fde-q-resume-{}", std::process::id())),
        ),
        llm: crate::test::common::test_resolver(db, provider).await,
    }
}

/// 混合工具挂起回归（DeepSeek 400 根因锁）：同轮 assistant 发出多个 tool_calls，
/// 其中已完成工具（未知工具 → error 结果）+ ask_user 挂起。挂起时已完成结果必须
/// 随 checkpoint 落库，Resume 后每个 call_id 都有配对的 tool 消息——否则上游
/// 校验 "An assistant message with 'tool_calls' must be followed by tool messages
/// responding to each 'tool_call_id'"（insufficient tool messages）。
#[tokio::test]
async fn mixed_tool_suspend_keeps_completed_results_in_checkpoint() {
    use crate::agent::provider::StreamEvent;
    use crate::shared::models::chat_message::MessageRole;
    use crate::shared::schema::chat::ToolCall;

    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws = std::env::temp_dir().join(format!("fde-q-mixed-{}", std::process::id()));
    let project_id = 997_004;
    let queue = Arc::new(MockQueue::new());

    // 第 1 步：未知工具（error 结果）+ ask_user（挂起）同轮混发；第 2 步：收口
    let mixed_step = vec![
        StreamEvent::ToolUse(ToolCall {
            id: "call-bad".to_string(),
            name: "no_such_tool".to_string(),
            args: json!({}),
        }),
        StreamEvent::ToolUse(ToolCall {
            id: "call-ask".to_string(),
            name: "ask_user".to_string(),
            args: json!({"questions": [{"question_id": "q1", "text": "部署环境？"}]}),
        }),
        StreamEvent::End {
            stop_reason: "tool_use".to_string(),
            prompt_tokens: 10,
            completion_tokens: 10,
        },
    ];
    let provider = Arc::new(MockProvider::new(vec![
        mixed_step,
        step_text("已记录部署环境"),
    ]));
    let d = deps(&db, &queue, provider).await;

    let job = queue
        .enqueue(NewJob {
            project_id,
            kind: JobKind::Start,
            payload: Some(json!({ "content": "我要进销存", "batch": 1 })),
        })
        .await
        .expect("入队 Start");
    run_one(&d, job.clone()).await.expect("run_one");

    // 挂起时 checkpoint 已含已完成工具的结果消息（call-bad 的 error tool_result）
    let msgs_after_suspend = crate::shared::models::chat_message::Entity::find()
        .filter(crate::shared::models::chat_message::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查询消息");
    let tool_msgs: Vec<_> = msgs_after_suspend
        .iter()
        .filter(|m| m.role == MessageRole::Tool)
        .collect();
    assert_eq!(tool_msgs.len(), 1, "挂起时已完成工具结果落库");
    let content = tool_msgs[0].content.to_string();
    assert!(
        content.contains("call-bad") && content.contains("未知工具"),
        "error 结果随 checkpoint 落库：{content}"
    );
    assert!(
        !content.contains("call-ask"),
        "挂起调用的占位结果不落库（由 Resume 注入）：{content}"
    );

    // Resume：answers 注入挂起调用 → 收口；此后每个 call_id 都有配对 tool 消息
    let job2 = queue
        .enqueue(NewJob {
            project_id,
            kind: JobKind::Resume,
            payload: Some(json!({
                "decisions": [
                    {"toolUseId": "call-ask", "value": "[{\"questionId\":\"q1\",\"answer\":\"政务云\"}]"}
                ]
            })),
        })
        .await
        .expect("入队 Resume");
    run_one(&d, job2.clone()).await.expect("run_one resume");

    let msgs = crate::shared::models::chat_message::Entity::find()
        .filter(crate::shared::models::chat_message::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查询消息");
    let tool_results: Vec<String> = msgs
        .iter()
        .filter(|m| m.role == MessageRole::Tool)
        .flat_map(|m| {
            m.content
                .as_array()
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter_map(|b| {
                            b.get("tool_use_id")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string())
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
        .collect();
    assert!(
        tool_results.contains(&"call-bad".to_string())
            && tool_results.contains(&"call-ask".to_string()),
        "全部 call_id 均有配对 tool 消息：{tool_results:?}"
    );
    assert!(queue.completed().contains(&job2.id), "Resume 正常收口");

    std::fs::remove_dir_all(&ws).ok();
}

/// 挂起路径：Start job → ask_user 挂起 → 问卷出卷落库 + job 正常收口
#[tokio::test]
async fn suspend_creates_questionnaire_before_complete() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws = std::env::temp_dir().join(format!("fde-q-suspend-{}", std::process::id()));
    let project_id = 997_001;
    let queue = Arc::new(MockQueue::new());
    let provider = Arc::new(MockProvider::new(vec![step_ask_user()]));
    let d = deps(&db, &queue, provider).await;

    let job = queue
        .enqueue(NewJob {
            project_id,
            kind: JobKind::Start,
            payload: Some(json!({ "content": "我要进销存", "batch": 1 })),
        })
        .await
        .expect("入队 Start");
    run_one(&d, job.clone()).await.expect("run_one");

    // 挂起收口：job 已完成 + run waiting
    assert!(queue.completed().contains(&job.id), "挂起是正常收口");
    let run = crate::shared::models::agent_run::Entity::find()
        .filter(RunColumn::ProjectId.eq(project_id))
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run.status, "waiting");

    // 出卷时序红线：问卷轮次已在 complete 前落库
    let rounds = RoundEntity::find()
        .filter(RoundColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查询轮次");
    assert_eq!(rounds.len(), 1);
    assert_eq!(rounds[0].status, RoundStatus::Collecting);
    assert_eq!(rounds[0].run_id, run.id);
    assert_eq!(rounds[0].batch, run.batch);
    let items = ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(rounds[0].id))
        .all(&*db)
        .await
        .expect("查询题目");
    assert_eq!(items.len(), 1, "step_ask_user 单题");
    assert_eq!(
        items[0].question_key, "call-1-0",
        "question_id 缺省回退\"调用 id-下标\"（跨调用不碰撞）"
    );

    // 崩溃重试路径（complete 前 job 重试 → 幂等重出卷不重复）：
    // 直接重放同一挂起快照，模拟 reclaim 后 job 重新执行
    let snapshots = vec![SuspendSnapshot {
        tool_use_id: "call-1".to_string(),
        purpose: RoundPurpose::Ask,
        questions: vec![QuestionDraft {
            key: "0".to_string(),
            text: "系统的主要用户是谁？".to_string(),
            options: Some(vec!["内部员工".to_string(), "外部客户".to_string()]),
            multi_select: false,
            display_text: None,
            display_options: None,
        }],
    }];
    ensure_rounds_on_suspend(
        &db,
        SuspendContext {
            project_id,
            run_id: run.id,
            batch: run.batch,
            turn: None,
            summary: None,
            purpose: RoundPurpose::Ask,
        },
        &snapshots,
    )
    .await
    .expect("重放出卷");
    let rounds = RoundEntity::find()
        .filter(RoundColumn::RunId.eq(run.id))
        .all(&*db)
        .await
        .expect("查询轮次");
    assert_eq!(rounds.len(), 1, "幂等 ensure 自愈，不产生第二轮");

    std::fs::remove_dir_all(&ws).ok();
}

/// 恢复续跑路径：答满提交 → Resume → tool_result 注入全部答案（零丢失）→ 收口不动问卷
#[tokio::test]
async fn resume_injects_all_answers_into_tool_result() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws = std::env::temp_dir().join(format!("fde-q-inject-{}", std::process::id()));
    let project_id = 997_002;
    let queue = Arc::new(MockQueue::new());

    // 预置 waiting run（两个挂起调用，各一题）+ collecting 问卷轮
    let now = crate::shared::models::base::now_millis();
    let run_id = crate::shared::models::base::next_id();
    let call_ids = ["call-a", "call-b"];
    crate::shared::models::agent_run::ActiveModel {
        id: Set(run_id),
        project_id: Set(project_id),
        status: Set("waiting".to_string()),
        batch: Set(1),
        turn: Set(1),
        total_turns: Set(24),
        cost_cny: Set(0.01),
        state: Set(Some(json!({"suspendedCalls": [
            {"toolUseId": "call-a", "toolName": "ask_user", "args": {"questions": [
                {"question_id": "q1", "text": "部署环境？"}]}},
            {"toolUseId": "call-b", "toolName": "ask_user", "args": {"questions": [
                {"question_id": "q2", "text": "预算范围？"}]}}
        ]}))),
        summary: Set(None),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("预置 waiting run");

    use sea_orm::Set;
    let round_id = crate::shared::models::base::next_id();
    crate::shared::models::questionnaire_round::ActiveModel {
        id: Set(round_id),
        project_id: Set(project_id),
        run_id: Set(run_id),
        batch: Set(1),
        turn: Set(Some(1)),
        summary: Set(None),
        status: Set(RoundStatus::Collecting),
        tool_use_ids: Set(json!(call_ids)),
        purpose: Set(RoundPurpose::Ask),
        baseline_id: Set(None),
        created_at: Set(now),
        submitted_at: Set(None),
    }
    .insert(&*db)
    .await
    .expect("预置问卷轮");
    for (key, text) in [("q1", "部署环境？"), ("q2", "预算范围？")] {
        crate::shared::models::questionnaire_item::ActiveModel {
            id: Set(crate::shared::models::base::next_id()),
            round_id: Set(round_id),
            project_id: Set(project_id),
            question_key: Set(key.to_string()),
            sort_order: Set(0),
            question: Set(text.to_string()),
            options: Set(None),
            multi_select: Set(false),
            answer: Set(None),
            answer_text: Set(None),
            status: Set(crate::shared::models::questionnaire_item::ItemStatus::Unanswered),
            display_question: Set(None),
            display_options: Set(None),
            display_answer: Set(None),
            answer_source: Set(None),
            created_at: Set(now),
            answered_at: Set(None),
        }
        .insert(&*db)
        .await
        .expect("预置题目");
    }

    // Resume job：decisions 覆盖全部挂起调用（q2 skip → None）
    let provider = Arc::new(MockProvider::new(vec![step_text("已记录部署环境与预算")]));
    let d = deps(&db, &queue, provider).await;
    let job = queue
        .enqueue(NewJob {
            project_id,
            kind: JobKind::Resume,
            payload: Some(json!({
                "decisions": [
                    {"toolUseId": "call-a", "value": "[{\"questionId\":\"q1\",\"answer\":\"政务云\"}]"},
                    {"toolUseId": "call-b", "value": null}
                ]
            })),
        })
        .await
        .expect("入队 Resume");
    run_one(&d, job.clone()).await.expect("run_one");

    // G6 零丢失：重放的决策答案落为 tool 消息（含 skip 题的跳过语义）
    let msgs = crate::shared::models::chat_message::Entity::find()
        .filter(crate::shared::models::chat_message::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查询消息");
    let tool_msgs: Vec<_> = msgs
        .iter()
        .filter(|m| m.role == crate::shared::models::chat_message::MessageRole::Tool)
        .collect();
    assert_eq!(tool_msgs.len(), 1);
    let content = tool_msgs[0].content.to_string();
    assert!(
        content.contains("政务云"),
        "答案进入 tool_result：{content}"
    );
    assert!(
        content.contains("（用户未回答此问题，已跳过）"),
        "skip 题注入跳过语义：{content}"
    );

    // 收口：run completed + 问卷不动（ADR-010 独立生命周期，轮保持 collecting 等待作答）
    assert!(queue.completed().contains(&job.id));
    let run = crate::shared::models::agent_run::Entity::find_by_id(run_id)
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run.status, "completed");
    let round = crate::shared::models::questionnaire_round::Entity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查询轮次")
        .expect("轮次应存在");
    assert_eq!(round.status, RoundStatus::Collecting, "收口不作废问卷");

    std::fs::remove_dir_all(&ws).ok();
}

/// "忽略续跑"路径（waiting 态纯文本不再充当答卷）：
/// deferredInput 续跑 → tool_result 注入"忽略 + 新输入"构造（问题不作答）→
/// 收口时问卷轮仍 collecting → run 自动重回 waiting（原挂起调用恢复）；
/// 随后答卷 Resume（补答通道）→ 正常收口
#[tokio::test]
async fn defer_resume_keeps_round_collecting_and_resuspends() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws = std::env::temp_dir().join(format!("fde-q-defer-{}", std::process::id()));
    let project_id = 997_005;
    let queue = Arc::new(MockQueue::new());

    // 预置 waiting run（1 个挂起调用）+ collecting 问卷轮（1 题）
    let now = crate::shared::models::base::now_millis();
    let run_id = crate::shared::models::base::next_id();
    crate::shared::models::agent_run::ActiveModel {
        id: Set(run_id),
        project_id: Set(project_id),
        status: Set("waiting".to_string()),
        batch: Set(1),
        turn: Set(1),
        total_turns: Set(24),
        cost_cny: Set(0.01),
        state: Set(Some(json!({"suspendedCalls": [
            {"toolUseId": "call-a", "toolName": "ask_user", "args": {"questions": [
                {"question_id": "q1", "text": "部署环境？"}]}}
        ]}))),
        summary: Set(None),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("预置 waiting run");

    let round_id = crate::shared::models::base::next_id();
    crate::shared::models::questionnaire_round::ActiveModel {
        id: Set(round_id),
        project_id: Set(project_id),
        run_id: Set(run_id),
        batch: Set(1),
        turn: Set(Some(1)),
        summary: Set(None),
        status: Set(RoundStatus::Collecting),
        tool_use_ids: Set(json!(["call-a"])),
        purpose: Set(RoundPurpose::Ask),
        baseline_id: Set(None),
        created_at: Set(now),
        submitted_at: Set(None),
    }
    .insert(&*db)
    .await
    .expect("预置问卷轮");
    crate::shared::models::questionnaire_item::ActiveModel {
        id: Set(crate::shared::models::base::next_id()),
        round_id: Set(round_id),
        project_id: Set(project_id),
        question_key: Set("q1".to_string()),
        sort_order: Set(0),
        question: Set("部署环境？".to_string()),
        options: Set(None),
        multi_select: Set(false),
        answer: Set(None),
        answer_text: Set(None),
        status: Set(crate::shared::models::questionnaire_item::ItemStatus::Unanswered),
        display_question: Set(None),
        display_options: Set(None),
        display_answer: Set(None),
        answer_source: Set(None),
        created_at: Set(now),
        answered_at: Set(None),
    }
    .insert(&*db)
    .await
    .expect("预置题目");

    // 第一步：忽略续跑（deferredInput，decisions 全空）→ 第二步：答卷补答
    let provider = Arc::new(MockProvider::new(vec![
        step_text("已收到新输入，继续整理登录模块"),
        step_text("已记录部署环境：政务云"),
    ]));
    let d = deps(&db, &queue, provider).await;

    let job = queue
        .enqueue(NewJob {
            project_id,
            kind: JobKind::Resume,
            payload: Some(json!({
                "decisions": [{"toolUseId": "call-a", "value": null}],
                "deferredInput": "先继续做登录模块"
            })),
        })
        .await
        .expect("入队 Resume（defer）");
    run_one(&d, job.clone()).await.expect("run_one defer");

    // tool_result 注入"忽略 + 新输入"构造（不充当答案）
    async fn tool_contents(db: &sea_orm::DatabaseConnection, project_id: i64) -> Vec<String> {
        let msgs = crate::shared::models::chat_message::Entity::find()
            .filter(crate::shared::models::chat_message::Column::ProjectId.eq(project_id))
            .all(db)
            .await
            .expect("查询消息");
        msgs.iter()
            .filter(|m| m.role == crate::shared::models::chat_message::MessageRole::Tool)
            .map(|m| m.content.to_string())
            .collect::<Vec<_>>()
    }
    let content = tool_contents(&db, project_id).await.join("\n");
    assert!(
        content.contains("暂时忽略"),
        "忽略语义进入 tool_result：{content}"
    );
    assert!(
        content.contains("先继续做登录模块"),
        "新输入进入 tool_result：{content}"
    );

    // 自动重挂起：run 重回 waiting + 原挂起调用恢复；问卷轮保持 collecting
    assert!(queue.completed().contains(&job.id), "defer Resume 正常收口");
    let run = crate::shared::models::agent_run::Entity::find_by_id(run_id)
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run.status, "waiting", "未答完的问题 → 自动重回挂起态");
    let state = run.state.expect("重挂起应有 state");
    assert!(
        state.to_string().contains("call-a"),
        "原挂起调用恢复：{state}"
    );
    let round = crate::shared::models::questionnaire_round::Entity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查询轮次")
        .expect("轮次应存在");
    assert_eq!(round.status, RoundStatus::Collecting, "挂起问题不被打破");

    // 补答 Resume：答案覆盖注入（补答通道）→ 正常收口（测试未走 submit；
    // 生产中答卷轮已 Submitted，收口不动问卷）
    let job2 = queue
        .enqueue(NewJob {
            project_id,
            kind: JobKind::Resume,
            payload: Some(json!({
                "decisions": [
                    {"toolUseId": "call-a", "value": "[{\"questionId\":\"q1\",\"answer\":\"政务云\"}]"}
                ]
            })),
        })
        .await
        .expect("入队 Resume（补答）");
    run_one(&d, job2.clone()).await.expect("run_one 补答");

    assert!(queue.completed().contains(&job2.id), "补答 Resume 正常收口");
    let run = crate::shared::models::agent_run::Entity::find_by_id(run_id)
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run.status, "completed");
    let contents = tool_contents(&db, project_id).await.join("\n");
    assert!(contents.contains("政务云"), "补答答案落库：{contents}");

    std::fs::remove_dir_all(&ws).ok();
}

/// 二次核对路径：decisions 不覆盖全部挂起调用 → run failed + NOTIFY（G6 fail-fast）
#[tokio::test]
async fn resume_with_incomplete_decisions_fails_run() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let ws = std::env::temp_dir().join(format!("fde-q-guard-{}", std::process::id()));
    let project_id = 997_003;
    let queue = Arc::new(MockQueue::new());

    let now = crate::shared::models::base::now_millis();
    let run_id = crate::shared::models::base::next_id();
    crate::shared::models::agent_run::ActiveModel {
        id: Set(run_id),
        project_id: Set(project_id),
        status: Set("waiting".to_string()),
        batch: Set(1),
        turn: Set(1),
        total_turns: Set(24),
        cost_cny: Set(0.01),
        state: Set(Some(json!({"suspendedCalls": [
            {"toolUseId": "call-a", "toolName": "ask_user", "args": {}},
            {"toolUseId": "call-b", "toolName": "ask_user", "args": {}}
        ]}))),
        summary: Set(None),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("预置 waiting run");

    // 只带一个 decision（缺 call-b）→ 二次核对拒绝入 run
    let provider = Arc::new(MockProvider::new(vec![step_text("不应被调用")]));
    let d = deps(&db, &queue, provider).await;
    let job = queue
        .enqueue(NewJob {
            project_id,
            kind: JobKind::Resume,
            payload: Some(json!({
                "decisions": [{"toolUseId": "call-a", "value": "答案"}]
            })),
        })
        .await
        .expect("入队 Resume");
    run_one(&d, job.clone())
        .await
        .expect("run_one 不应报错（fail-fast 走收口）");

    assert!(
        queue
            .failed()
            .iter()
            .any(|(_, r)| r.contains("答卷决策不完整")),
        "fail-fast 理由：{:?}",
        queue.failed()
    );
    let run = crate::shared::models::agent_run::Entity::find_by_id(run_id)
        .one(&*db)
        .await
        .expect("查询 run")
        .expect("run 应存在");
    assert_eq!(run.status, "failed", "决策不完整 → run failed");

    std::fs::remove_dir_all(&ws).ok();
}
