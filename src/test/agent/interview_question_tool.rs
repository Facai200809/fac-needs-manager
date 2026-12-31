//! interview_question 工具：三态结构校验 + 出卡写表断言（ADR-018 步骤 03 +
//! 闭合机制修订：状态权威写 interview_question_cards 表，JSON 带表行 id）+
//! wrap_up 审计硬闸门四态用例（ADR-020，FDE_TEST_DATABASE_URL 活体库）

use std::sync::Arc;

use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::json;

use crate::agent::provider::LlmResolver;
use crate::agent::tools::interview_question::InterviewQuestion;
use crate::agent::tools::{Tool, ToolContext};
use crate::shared::audit_domain::AUDIT_DIMENSIONS;
use crate::shared::interview_domain::{QuestionCardStatus, parse_card_text};
use crate::shared::models::base::next_id;
use crate::shared::models::completeness_audit::{Column as AuditColumn, Entity as AuditEntity};
use crate::shared::models::interview_question_card::{
    CardStatus, Column as CardColumn, Entity as CardEntity,
};
use crate::test::common::{MockProvider, connect_test_db, step_text, test_resolver};
use crate::test::worker::auditor_flow::{audit_text_fenced, seed_baseline_with_req};

/// 纯内存上下文（不触库，仅覆盖校验类分支——校验先于落库发生）
fn ctx() -> ToolContext {
    ToolContext {
        session_id: "s".to_string(),
        project_id: 1,
        workspace: std::env::temp_dir(),
        batch: 1,
        turn: 1,
        db: None,
        run_id: None,
        llm: None,
        prototype_build: None,
    }
}

/// 活体库上下文（interview_question_cards 表）
async fn db_ctx(db: &sea_orm::DatabaseConnection, project_id: i64) -> ToolContext {
    ToolContext {
        session_id: "s".to_string(),
        project_id,
        workspace: std::env::temp_dir(),
        batch: 7,
        turn: 1,
        db: Some(db.clone()),
        run_id: None,
        llm: None,
        prototype_build: None,
    }
}

/// 闸门全注入上下文（db + llm + run_id，wrap_up 审计路径）
async fn gate_ctx(
    db: &sea_orm::DatabaseConnection,
    llm: Arc<LlmResolver>,
    project_id: i64,
) -> ToolContext {
    ToolContext {
        session_id: "s".to_string(),
        project_id,
        workspace: std::env::temp_dir(),
        batch: 7,
        turn: 3,
        db: Some(db.clone()),
        run_id: Some(42),
        llm: Some(llm),
        prototype_build: None,
    }
}

/// 查某项目题卡行
async fn cards_of(db: &sea_orm::DatabaseConnection, project_id: i64) -> Vec<CardStatus> {
    CardEntity::find()
        .filter(CardColumn::ProjectId.eq(project_id))
        .all(db)
        .await
        .expect("查题卡")
        .into_iter()
        .map(|r| r.status)
        .collect()
}

/// 查某项目审计记录数
async fn audit_count(db: &sea_orm::DatabaseConnection, project_id: i64) -> u64 {
    AuditEntity::find()
        .filter(AuditColumn::ProjectId.eq(project_id))
        .count(db)
        .await
        .expect("查审计记录")
}

/// ask 态：main 必填非空（校验分支无需库）；未知 status 拒绝
#[tokio::test]
async fn ask_requires_main_and_unknown_status_rejected() {
    let tool = InterviewQuestion;
    let err = tool.call(json!({"status": "ask"}), &ctx()).await;
    assert!(err.is_error, "ask 缺 main 应报错");

    let empty = tool
        .call(json!({"status": "ask", "main": "   "}), &ctx())
        .await;
    assert!(empty.is_error, "main 全空白应报错");

    let bad = tool.call(json!({"status": "shout"}), &ctx()).await;
    assert!(bad.is_error, "未知 status 拒绝");

    // wrap_up 收尾文案必填（结构校验先于审计闸门发生）
    let wrap_no_main = tool.call(json!({"status": "wrap_up"}), &ctx()).await;
    assert!(wrap_no_main.is_error, "wrap_up 缺 main 应报错");
}

/// ask 态：产出题卡 JSON（带表行 id）并写状态表（status/main/follow_ups/batch 一致）
#[tokio::test]
async fn ask_emits_card_json_and_persists_row() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let tool = InterviewQuestion;
    let out = tool
        .call(
            json!({"status": "ask", "main": "这个系统主要给谁用？", "follow_ups": ["问法一", "问法二", "问法三"]}),
            &db_ctx(&db, 1).await,
        )
        .await;
    assert!(!out.is_error);
    let card = parse_card_text(&out.content).unwrap_or_else(|| panic!("content 应为题卡 JSON"));
    assert_eq!(card.status, QuestionCardStatus::Ask);
    assert!(card.id > 0, "表行 id 应回写进 JSON");
    assert_eq!(card.follow_ups.len(), 2, "follow_ups 上限 2");

    let row = CardEntity::find_by_id(card.id)
        .one(&*db)
        .await
        .unwrap_or_else(|e| panic!("查卡行: {e}"))
        .unwrap_or_else(|| panic!("卡行应已落库"));
    assert_eq!(row.project_id, 1);
    assert_eq!(row.status, CardStatus::Ask);
    assert_eq!(row.main, "这个系统主要给谁用？");
    assert_eq!(row.batch, Some(7), "batch 记录发出 run");
    assert!(row.message_id.is_none(), "message_id 由落库点回填");
}

/// listen 态：不出题（main 可空）也落 listen 行（wrap_up 成功落卡由闸门 AllClosed
/// 用例覆盖——闸门要求 llm/run_id 注入，纯结构校验路径不再有 wrap_up 直通成功）
#[tokio::test]
async fn listen_persists_row() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let tool = InterviewQuestion;
    let c = db_ctx(&db, 2).await;

    let listen = tool.call(json!({"status": "listen"}), &c).await;
    assert!(!listen.is_error, "listen 也落表");
    let lcard = parse_card_text(&listen.content).unwrap_or_else(|| panic!("listen 卡 JSON"));
    let lrow = CardEntity::find_by_id(lcard.id)
        .one(&*db)
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("listen 行应落库"));
    assert_eq!(lrow.status, CardStatus::Listen);
    assert!(lrow.main.is_empty());
}

/// 无库注入：落库阶段报 error 结果，不 panic
#[tokio::test]
async fn missing_db_yields_error_result() {
    let tool = InterviewQuestion;
    let out = tool
        .call(json!({"status": "ask", "main": "问题"}), &ctx())
        .await;
    assert!(out.is_error, "db 未注入应返回 error 结果");
}

/// 工具规格登记：registry::interview 八件（ADR-019 决策 1 修订补挂
/// ask_user/baseline_seal + artifact_registry），开周期类工具仍不在列
#[test]
fn interview_registry_contains_eight_tools() {
    let registry = crate::agent::tools::ToolRegistry::interview();
    let names: Vec<String> = registry.specs().into_iter().map(|s| s.name).collect();
    assert_eq!(names.len(), 8, "interview registry 八件：{:?}", names);
    for expected in [
        "interview_question",
        "interview_answer",
        "requirement_write",
        "requirement_query",
        "workspace_files",
        "artifact_registry",
        "ask_user",
        "baseline_seal",
    ] {
        assert!(names.iter().any(|n| n == expected), "缺少 {expected}");
    }
    for excluded in ["baseline_create", "baseline_query", "questionnaire_answer"] {
        assert!(
            !names.iter().any(|n| n == excluded),
            "{excluded} 不应出现在 interview registry"
        );
    }
}

/// wrap_up 无注入（db/llm/run_id 缺一即拒）：闸门入口 error，不 panic
#[tokio::test]
async fn wrap_up_without_injections_rejected() {
    let tool = InterviewQuestion;
    let out = tool
        .call(json!({"status": "wrap_up", "main": "收尾"}), &ctx())
        .await;
    assert!(out.is_error, "闸门注入缺失应返回 error 结果");
}

/// wrap_up OpenGaps → 拒绝出卡：error 附缺口清单；卡表无 wrap_up 行；审计记录照常落库
#[tokio::test]
async fn wrap_up_open_gaps_rejects_card_and_records_audit() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let rid = seed_baseline_with_req(&db, project_id).await;
    let mock = Arc::new(MockProvider::new(vec![step_text(&audit_text_fenced(&[(
        "role_goal",
        vec![rid],
    )]))]));
    let llm = test_resolver(&db, mock).await;
    let tool = InterviewQuestion;

    let out = tool
        .call(
            json!({"status": "wrap_up", "main": "没有要补充的就到这里"}),
            &gate_ctx(&db, llm, project_id).await,
        )
        .await;
    assert!(out.is_error, "OpenGaps 应拒绝出卡");
    assert!(out.content.contains("不允许出收尾卡"), "{}", out.content);
    assert!(
        out.content.contains("维度缺口"),
        "缺口 description 应出现在拒绝文本: {}",
        out.content
    );

    let statuses = cards_of(&db, project_id).await;
    assert!(
        !statuses.iter().any(|s| *s == CardStatus::WrapUp),
        "被拒收尾卡不得进题卡表: {:?}",
        statuses
    );
    assert_eq!(
        audit_count(&db, project_id).await,
        1,
        "审计记录照常落库存档"
    );
}

/// wrap_up AllClosed → 放行落卡：七维全 closed（evidenceIds 引用真实条目 id）
#[tokio::test]
async fn wrap_up_all_closed_persists_card() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let rid = seed_baseline_with_req(&db, project_id).await;
    // 七维全部 closed，证据引用真实落库条目 id（白名单外 id 会被证据校验拒绝）
    let closed: Vec<(&str, Vec<i64>)> = AUDIT_DIMENSIONS
        .iter()
        .map(|(k, _, _)| (*k, vec![rid]))
        .collect();
    let mock = Arc::new(MockProvider::new(vec![step_text(&audit_text_fenced(
        &closed,
    ))]));
    let llm = test_resolver(&db, mock).await;
    let tool = InterviewQuestion;

    let out = tool
        .call(
            json!({"status": "wrap_up", "main": "七维已收口，访谈结束"}),
            &gate_ctx(&db, llm, project_id).await,
        )
        .await;
    assert!(!out.is_error, "AllClosed 应放行: {}", out.content);
    let card = parse_card_text(&out.content).unwrap_or_else(|| panic!("content 应为题卡 JSON"));
    assert_eq!(card.status, QuestionCardStatus::WrapUp);

    let row = CardEntity::find_by_id(card.id)
        .one(&*db)
        .await
        .expect("查卡行")
        .unwrap_or_else(|| panic!("wrap_up 行应落库"));
    assert_eq!(row.status, CardStatus::WrapUp);
    assert_eq!(row.project_id, project_id);
    assert_eq!(audit_count(&db, project_id).await, 1, "闸门审计落库一次");
}

/// wrap_up 审计 Err（两次解析失败）→ 拒绝出卡，卡表零新增
#[tokio::test]
async fn wrap_up_audit_error_rejects_card() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    seed_baseline_with_req(&db, project_id).await;
    let mock = Arc::new(MockProvider::new(vec![
        step_text("抱歉，我不知道该输出什么。"),
        step_text("依旧垃圾输出"),
    ]));
    let llm = test_resolver(&db, mock).await;
    let tool = InterviewQuestion;

    let out = tool
        .call(
            json!({"status": "wrap_up", "main": "收尾"}),
            &gate_ctx(&db, llm, project_id).await,
        )
        .await;
    assert!(out.is_error, "审计 Err 应拒绝出卡");
    assert!(out.content.contains("审计执行失败"), "{}", out.content);
    assert!(
        cards_of(&db, project_id).await.is_empty(),
        "审计失败不落任何题卡行"
    );
}

/// wrap_up Skipped（条目为空）→ 拒绝：零条目不能体面收尾
#[tokio::test]
async fn wrap_up_skipped_empty_entries_rejects_card() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let llm = test_resolver(&db, Arc::new(MockProvider::new(vec![]))).await;
    let tool = InterviewQuestion;

    let out = tool
        .call(
            json!({"status": "wrap_up", "main": "收尾"}),
            &gate_ctx(&db, llm, project_id).await,
        )
        .await;
    assert!(out.is_error, "Skipped 应拒绝出卡");
    assert!(out.content.contains("条目为空"), "{}", out.content);
    assert!(
        cards_of(&db, project_id).await.is_empty(),
        "Skipped 拒绝不落题卡行"
    );
    assert_eq!(audit_count(&db, project_id).await, 0, "跳过不落审计");
}

/// ask/listen 不触发审计（闸门只对 wrap_up 生效）：OpenGaps 环境下照常落卡、审计零新增
#[tokio::test]
async fn ask_and_listen_do_not_trigger_audit() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let rid = seed_baseline_with_req(&db, project_id).await;
    let mock = Arc::new(MockProvider::new(vec![step_text(&audit_text_fenced(&[(
        "role_goal",
        vec![rid],
    )]))]));
    let llm = test_resolver(&db, mock).await;
    let tool = InterviewQuestion;
    let c = gate_ctx(&db, llm, project_id).await;

    let ask = tool
        .call(json!({"status": "ask", "main": "这个系统主要给谁用？"}), &c)
        .await;
    assert!(!ask.is_error, "ask 不受闸门影响: {}", ask.content);
    let listen = tool.call(json!({"status": "listen"}), &c).await;
    assert!(!listen.is_error, "listen 不受闸门影响: {}", listen.content);

    let statuses = cards_of(&db, project_id).await;
    assert!(statuses.contains(&CardStatus::Ask) && statuses.contains(&CardStatus::Listen));
    assert_eq!(
        audit_count(&db, project_id).await,
        0,
        "ask/listen 不触发审计"
    );
}
