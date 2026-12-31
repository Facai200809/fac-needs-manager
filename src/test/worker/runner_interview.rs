//! runner 访谈模式：历史折叠（纯函数）· build_session mode 装配 · 首问角色校准（活体库）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库）
//!
//! 覆盖目标: src::worker::runner::{compact_interview_history, build_session,
//! ensure_speaker_calibration, apply_calibrated_render}

use std::sync::Arc;

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::shared::interview_domain::{
    QUESTION_CARD_KIND, QuestionCard, QuestionCardStatus, render_fragment_turn,
};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::chat_message::{
    ActiveModel as MsgActive, Column as MsgColumn, Entity as MsgEntity, MessageRole,
};
use crate::shared::models::meeting_fragment::{
    ActiveModel as FragmentActive, Entity as FragmentEntity,
};
use crate::shared::models::project::{ActiveModel as ProjActive, Entity as ProjEntity};
use crate::shared::schema::chat::{ContentBlock, Message};
use crate::test::common::{MockQueue, connect_test_db, test_cfg, test_resolver};
use crate::worker::runner::{
    WorkerDeps, apply_calibrated_render, build_session, compact_interview_history,
    ensure_speaker_calibration,
};

/// interview 模式装配：访谈提示词 + 短轮次预算；digest 通道承载未闭合题卡摘要
/// （闭合机制修订：引导 interview_answer 闭合），审计 digest 短路
#[tokio::test]
async fn build_session_routes_interview_mode() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let deps = deps_for(&db).await;
    let session = build_session(
        &deps,
        1,
        crate::shared::interview_domain::MODE_INTERVIEW,
        1,
        Some("【未闭合题卡】\n- （cardId=1）待问问题".to_string()),
        Some("审计摘要（interview 模式应被短路）".to_string()),
    );
    assert!(
        session
            .config
            .system_prompt
            .starts_with("你是 FDE 现场访谈助手")
    );
    assert!(
        session.config.system_prompt.contains("【未闭合题卡】")
            && session.config.system_prompt.contains("interview_answer"),
        "interview 模式注入未闭合题卡摘要与闭合引导"
    );
    assert!(
        !session.config.system_prompt.contains("审计摘要"),
        "interview 模式不注入审计 digest"
    );
    assert_eq!(
        session.budget.max_turns, 6,
        "interview 短轮次预算（interview-max-turns 默认 6）"
    );
}

/// questionnaire 模式装配：既有提示词与 24 轮预算零改动
#[tokio::test]
async fn build_session_questionnaire_mode_unchanged() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let deps = deps_for(&db).await;
    let session = build_session(
        &deps,
        1,
        crate::shared::interview_domain::MODE_QUESTIONNAIRE,
        1,
        None,
        None,
    );
    assert!(
        session
            .config
            .system_prompt
            .starts_with("你是 FDE 需求管理助手")
    );
    assert_eq!(session.budget.max_turns, 24);
}

// ── 历史折叠（纯函数，无库） ──

/// 构造消息序列：n 条（片段用户消息 / assistant / tool 交替）
fn history(n: usize) -> Vec<Message> {
    (0..n)
        .map(|i| {
            if i % 3 == 0 {
                Message::user(format!(
                    "【访谈片段 seq={}】[fragment:{}]\n客户：内容{i}",
                    i + 1,
                    i + 1
                ))
            } else if i % 3 == 1 {
                Message {
                    role: crate::shared::schema::chat::MessageRole::Assistant,
                    content: vec![ContentBlock::tool_use(
                        format!("call-{i}"),
                        "interview_question",
                        json!({}),
                    )],
                    batch: Some(1),
                    turn: Some(1),
                }
            } else {
                Message {
                    role: crate::shared::schema::chat::MessageRole::Tool,
                    content: vec![ContentBlock::tool_result_ok(format!("call-{i}"), "{}")],
                    batch: Some(1),
                    turn: Some(1),
                }
            }
        })
        .collect()
}

/// 折叠：头部片段消息替换为一条汇总，assistant/tool 对全保留
#[test]
fn compact_folds_head_fragment_messages() {
    let mut messages = history(30);
    let tool_pairs_before = messages
        .iter()
        .filter(|m| m.role == crate::shared::schema::chat::MessageRole::Tool)
        .count();
    compact_interview_history(&mut messages, 20);
    assert_eq!(
        messages.len(),
        27,
        "头部 10 条中 4 条片段折叠为 1 条汇总（30-4+1）"
    );
    let summary = &messages[0];
    assert!(
        summary.text().contains("4 条访谈片段已省略"),
        "折叠计数正确：{}",
        summary.text()
    );
    assert!(summary.text().contains("requirement_query"));
    // ToolUse/ToolResult 对未受折叠影响（DeepSeek 配对校验生命线）
    let tool_msgs = messages
        .iter()
        .filter(|m| m.role == crate::shared::schema::chat::MessageRole::Tool)
        .count();
    assert_eq!(tool_msgs, tool_pairs_before, "tool 消息一律保留");
    // 保留窗口内片段消息不被折叠
    let tail_fragments = messages[1..]
        .iter()
        .filter(|m| m.text().contains("【访谈片段 seq="))
        .count();
    assert!(tail_fragments > 0, "最近窗口内片段保留");
}

/// 折叠幂等：汇总消息不是片段前缀，再折一次不再变化
#[test]
fn compact_is_idempotent() {
    let mut messages = history(30);
    compact_interview_history(&mut messages, 20);
    let after_first = messages.clone();
    compact_interview_history(&mut messages, 20);
    assert_eq!(messages, after_first);
}

/// 短历史不折叠；头部无片段消息也不折叠
#[test]
fn compact_skips_short_or_fragment_free_head() {
    let mut short = history(5);
    compact_interview_history(&mut short, 20);
    assert_eq!(short.len(), 5, "len <= keep_recent 原样返回");

    // 头部全部是非片段用户消息 → 不折叠
    let mut non_fragment: Vec<Message> = (0..30)
        .map(|i| Message::user(format!("普通输入 {i}")))
        .collect();
    compact_interview_history(&mut non_fragment, 20);
    assert_eq!(non_fragment.len(), 30, "无片段消息可折，原样返回");
}

/// 队列形态回归：一轮 run 出多张卡的 ToolUse/ToolResult 配对在折叠后完整
/// （DeepSeek 配对校验生命线——队列卡越多风险越大，必须有安全网钉住）
#[test]
fn compact_multi_card_run_keeps_tool_pairs() {
    // 一轮多卡 run：片段 → 3 次出题（tool_use/tool_result 对）→ 片段 → 再 2 次 → 尾部保留窗口
    let tool_ids = ["call-a", "call-b", "call-c", "call-d", "call-e"];
    let mut messages: Vec<Message> = Vec::new();
    for (i, id) in tool_ids.iter().enumerate() {
        messages.push(Message::user(format!(
            "【访谈片段 seq={}】[fragment:{}]\n客户：片段{i}",
            i + 1,
            i + 1
        )));
        messages.push(Message {
            role: crate::shared::schema::chat::MessageRole::Assistant,
            content: vec![ContentBlock::tool_use(
                id.to_string(),
                "interview_question",
                json!({}),
            )],
            batch: Some(1),
            turn: Some(1),
        });
        messages.push(Message {
            role: crate::shared::schema::chat::MessageRole::Tool,
            content: vec![ContentBlock::tool_result_ok(id.to_string(), "{}")],
            batch: Some(1),
            turn: Some(1),
        });
    }
    messages.push(Message::user(
        "【访谈片段 seq=9】[fragment:9]\n客户：尾巴片段",
    ));
    compact_interview_history(&mut messages, 4);

    // 折叠只动片段消息，5 对 tool_use/tool_result 全部保留且一一配对
    let use_ids: Vec<String> = messages
        .iter()
        .filter(|m| m.role == crate::shared::schema::chat::MessageRole::Assistant)
        .filter_map(|m| match &m.content[0] {
            ContentBlock::ToolUse { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect();
    let result_ids: Vec<String> = messages
        .iter()
        .filter(|m| m.role == crate::shared::schema::chat::MessageRole::Tool)
        .filter_map(|m| match &m.content[0] {
            ContentBlock::ToolResult { tool_use_id, .. } => Some(tool_use_id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(use_ids.len(), tool_ids.len(), "全部 ToolUse 保留");
    assert_eq!(result_ids.len(), tool_ids.len(), "全部 ToolResult 保留");
    for id in tool_ids {
        assert!(
            use_ids.iter().any(|u| u == id) && result_ids.iter().any(|r| r == id),
            "配对完整: {id}"
        );
    }
}

// ── 首问角色校准（活体库） ──

/// 依赖装配（db 复用 TestDb 连接；llm 用 mock resolver）
async fn deps_for(db: &sea_orm::DatabaseConnection) -> WorkerDeps {
    let mock = Arc::new(crate::test::common::MockProvider::new(vec![]));
    WorkerDeps {
        db: db.clone(),
        queue: Arc::new(MockQueue::new()),
        cfg: test_cfg(
            std::env::temp_dir().join(format!("fde-runner-interview-{}", std::process::id())),
        ),
        llm: test_resolver(db, mock).await,
    }
}

/// 预置 interview 项目
async fn seed_interview_project(db: &sea_orm::DatabaseConnection) -> i64 {
    let now = now_millis();
    let id = next_id();
    ProjActive {
        id: Set(id),
        name: Set("访谈校准测试".to_string()),
        description: Set(String::new()),
        mode: Set(crate::shared::interview_domain::MODE_INTERVIEW.to_string()),
        speaker_map: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        deleted_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建项目");
    id
}

/// 落一张 ask 题卡 tool 消息（题卡原文 = 校准对照文本）+ 状态表行
async fn seed_ask_card(db: &sea_orm::DatabaseConnection, project_id: i64, card_text: &str) -> i64 {
    let card = QuestionCard {
        kind: QUESTION_CARD_KIND.to_string(),
        id: 0,
        status: QuestionCardStatus::Ask,
        main: card_text.to_string(),
        follow_ups: vec![],
        created_at: now_millis(),
    };
    let msg_id = next_id();
    MsgActive {
        id: Set(msg_id),
        project_id: Set(project_id),
        role: Set(MessageRole::Tool),
        content: Set(json!([
            {"type": "tool_result", "tool_use_id": "call-1", "is_error": false,
             "suspended": false, "content": serde_json::to_string(&card).unwrap_or_default()}
        ])),
        run_id: Set(None),
        batch: Set(Some(1)),
        turn: Set(Some(1)),
        created_at: Set(now_millis()),
    }
    .insert(db)
    .await
    .expect("落题卡消息");
    use crate::shared::models::interview_question_card::ActiveModel as CardActive;
    CardActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        message_id: Set(Some(msg_id)),
        batch: Set(Some(1)),
        status: Set(crate::shared::models::interview_question_card::CardStatus::Ask),
        main: Set(card_text.to_string()),
        follow_ups: Set(json!([])),
        answer_summary: Set(None),
        created_at: Set(now_millis()),
        answered_at: Set(None),
    }
    .insert(db)
    .await
    .expect("落题卡行");
    msg_id
}

/// 落访谈片段（segments 含 FDE 照读分段 + 客户回答）
async fn seed_fragment(db: &sea_orm::DatabaseConnection, project_id: i64, seq: i32) -> i64 {
    let id = next_id();
    FragmentActive {
        id: Set(id),
        project_id: Set(project_id),
        seq: Set(seq),
        content: Set("拼接文本".to_string()),
        summary: Set(None),
        start_sec: Set(Some(0)),
        end_sec: Set(Some(60)),
        segments: Set(Some(json!([
            {"speaker": "用户A", "start": 0, "end": 15, "text": "这个系统的月产量数据是由谁统计的呢？"},
            {"speaker": "用户B", "start": 16, "end": 40, "text": "生产部每天记录，月底汇总给厂长"}
        ]))),
        created_at: Set(now_millis()),
    }
    .insert(db)
    .await
    .expect("落片段");
    id
}

/// 校准全链：无映射 → 题卡对照命中 → speaker_map 落库 + 用户消息渲染回填
#[tokio::test]
async fn calibration_writes_map_and_renders_message() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let deps = deps_for(&db).await;
    let project_id = seed_interview_project(&db).await;
    seed_ask_card(&db, project_id, "这个系统的月产量数据是由谁统计的呢？").await;
    let fragment_id = seed_fragment(&db, project_id, 1).await;
    let fragment = FragmentEntity::find_by_id(fragment_id)
        .one(&*db)
        .await
        .expect("查片段")
        .expect("片段存在");

    // 校准命中：写入 projects.speaker_map
    let map = ensure_speaker_calibration(&deps, project_id, &fragment)
        .await
        .expect("校准执行")
        .unwrap_or_else(|| panic!("应命中映射"));
    assert_eq!(map.fde, vec!["用户A".to_string()]);
    assert_eq!(map.customers, vec!["用户B".to_string()]);
    let proj = ProjEntity::find_by_id(project_id)
        .one(&*db)
        .await
        .expect("查项目")
        .expect("项目存在");
    assert!(proj.speaker_map.is_some(), "校准产物持久化");

    // 幂等：已校准项目直接返回既有映射（校准只发生一次）
    let again = ensure_speaker_calibration(&deps, project_id, &fragment)
        .await
        .expect("二次校准")
        .expect("直接返回既有映射");
    assert_eq!(again, map);

    // 用户消息渲染回填：先按 gateway 上报的未校准渲染落一条用户消息（batch=1），
    // 校准生效后由 apply_calibrated_render 就地更新为角色标注版
    let raw_render = render_fragment_turn(&fragment, None);
    MsgActive {
        id: Set(next_id()),
        project_id: Set(project_id),
        role: Set(MessageRole::User),
        content: Set(json!([{ "type": "text", "text": raw_render }])),
        run_id: Set(None),
        batch: Set(Some(1)),
        turn: Set(None),
        created_at: Set(now_millis()),
    }
    .insert(&*db)
    .await
    .expect("落用户消息");
    let rendered = render_fragment_turn(&fragment, proj.speaker_map.as_ref());
    apply_calibrated_render(&db, project_id, 1, &fragment, &map)
        .await
        .expect("渲染回填");
    let msg = MsgEntity::find()
        .filter(MsgColumn::ProjectId.eq(project_id))
        .filter(MsgColumn::Role.eq(MessageRole::User))
        .one(&*db)
        .await
        .expect("查消息")
        .unwrap_or_else(|| panic!("用户消息存在"));
    let text = msg
        .content
        .get(0)
        .and_then(|b| b.get("text"))
        .and_then(|t| t.as_str())
        .unwrap_or_default();
    assert_eq!(text, rendered);
    assert!(text.contains("客户经理(FDE)："), "校准标签已进消息文本");
}

/// 未出过题卡（首片段）→ 校准返回 None 不写库
#[tokio::test]
async fn calibration_skips_without_card() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let deps = deps_for(&db).await;
    let project_id = seed_interview_project(&db).await;
    let fragment_id = seed_fragment(&db, project_id, 1).await;
    let fragment = FragmentEntity::find_by_id(fragment_id)
        .one(&*db)
        .await
        .expect("查片段")
        .expect("片段存在");
    let out = ensure_speaker_calibration(&deps, project_id, &fragment)
        .await
        .expect("校准执行");
    assert!(out.is_none(), "无题卡不校准");
    let proj = ProjEntity::find_by_id(project_id)
        .one(&*db)
        .await
        .expect("查项目")
        .expect("项目存在");
    assert!(proj.speaker_map.is_none(), "未命中不写库，下个片段重试");
}
