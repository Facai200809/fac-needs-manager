//! baseline_tools：基线体系四工具的守卫语义（工具即守卫，ADR-013）
//! （FDE_TEST_DATABASE_URL 活体库；ask_user purpose 透传为纯内存）
//!
//! 覆盖目标: src::agent::tools::{baseline_create, baseline_query, requirement_query,
//! requirement_write, ask_user}

use std::path::PathBuf;
use std::sync::Arc;

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::agent::session::SuspendedCall;
use crate::agent::tools::{ToolContext, ToolRegistry};
use crate::shared::audit_domain::{self, DimensionAudit, DimensionStatus, GapDraft};
use crate::shared::models::questionnaire_round::RoundPurpose;
use crate::test::common::{MockProvider, connect_test_db, step_text};
use crate::worker::runner::snapshot_from_call;

/// 带活体库的 ctx
fn ctx_with_db(project_id: i64, db: &sea_orm::DatabaseConnection) -> ToolContext {
    ToolContext {
        session_id: "s-test".to_string(),
        project_id,
        workspace: std::env::temp_dir().join(format!("fde-tools-{}", std::process::id())),
        batch: 1,
        turn: 1,
        db: Some(db.clone()),
        run_id: Some(1),
        llm: None,
        prototype_build: None,
    }
}

/// requirement_write 无 open 基线 → error 结果（引导文案指向 baseline_create）
#[tokio::test]
async fn requirement_write_without_open_baseline_is_error_result() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let reg = ToolRegistry::v1();
    let ctx = ctx_with_db(990_001, &db);

    // attachment 来源无 id 真实性校验（quote 承载路径），不触发溯源拦截，
    // 直达 NoOpenBaseline 守卫——用例意图是"无 open 基线引导 baseline_create"
    let res = reg
        .get("requirement_write")
        .expect("工具应存在")
        .call(
            json!({
                "op": "add",
                "title": "盘点",
                "story": "作为仓管，想要盘点，以便对账",
                "acceptance_criteria": ["Given 有库存 When 盘点 Then 出报告"],
                "rationale": "客户原话",
                "sources": [{"kind": "attachment", "ref_id": 0, "quote": "uploads/需求.xlsx：我要盘点"}]
            }),
            &ctx,
        )
        .await;
    assert!(res.is_error, "无 open 基线应为 error 结果：{}", res.content);
    assert!(
        res.content.contains("baseline_create"),
        "引导文案应指向开周期：{}",
        res.content
    );
}

/// baseline_create OpenExists → error 结果；成功后 requirement_write 可写 + 变更登记
#[tokio::test]
async fn baseline_create_guards_open_exists_then_write_flow() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let reg = ToolRegistry::v1();
    let project_id = 990_002;
    let ctx = ctx_with_db(project_id, &db);

    // 基线 #1 已存在（ensure_initial）→ 再 create 应 error（OpenExists 引导文案）
    let created = crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("挂接基线 #1");
    let res = reg
        .get("baseline_create")
        .expect("工具应存在")
        .call(json!({"reason": "重复开周期"}), &ctx)
        .await;
    assert!(res.is_error, "已有 open 基线应为 error：{}", res.content);
    assert!(
        res.content.contains("baseline_query"),
        "引导文案应指向查询进度：{}",
        res.content
    );

    // requirement_write add 成功 → ok 结果含登记提示与 changeOp
    // （kind=message 溯源经真实性校验：先落一条真实用户消息并引用其 id）
    let msg_id = crate::shared::models::base::next_id();
    crate::shared::models::chat_message::ActiveModel {
        id: Set(msg_id),
        project_id: Set(project_id),
        role: Set(crate::shared::models::chat_message::MessageRole::User),
        content: Set(json!([{ "type": "text", "text": "我要盘点" }])),
        run_id: Set(None),
        batch: Set(None),
        turn: Set(None),
        created_at: Set(crate::shared::models::base::now_millis()),
    }
    .insert(&*db)
    .await
    .expect("建用户消息");
    let res = reg
        .get("requirement_write")
        .expect("工具应存在")
        .call(
            json!({
                "op": "add",
                "title": "盘点",
                "story": "作为仓管，想要盘点，以便对账",
                "acceptance_criteria": ["Given 有库存 When 盘点 Then 出报告"],
                "rationale": "客户原话",
                "sources": [{"kind": "message", "ref_id": msg_id, "quote": "我要盘点"}]
            }),
            &ctx,
        )
        .await;
    assert!(!res.is_error, "add 应成功：{}", res.content);
    assert!(
        res.content.contains("\"changeOp\":\"add\""),
        "结果含 changeOp：{}",
        res.content
    );
    assert!(
        res.content.contains("变更已登记"),
        "提示登记到基线：{}",
        res.content
    );

    // 缺 sources → error 结果（溯源强制）
    let res = reg
        .get("requirement_write")
        .expect("工具应存在")
        .call(
            json!({
                "op": "add",
                "title": "缺溯源",
                "story": "作为仓管，想要盘点，以便对账",
                "acceptance_criteria": [],
                "rationale": "客户原话",
                "sources": []
            }),
            &ctx,
        )
        .await;
    assert!(res.is_error, "空 sources 应 error：{}", res.content);
    assert!(
        res.content.contains("sources"),
        "错误应指明溯源要求：{}",
        res.content
    );

    // baseline_query scope=all → 列表含基线 #1
    let res = reg
        .get("baseline_query")
        .expect("工具应存在")
        .call(json!({"scope": "all"}), &ctx)
        .await;
    assert!(!res.is_error, "query 应成功：{}", res.content);
    assert!(
        res.content.contains(&created.id.to_string()),
        "列表含基线 id：{}",
        res.content
    );
}

/// 溯源真实性校验（编造防线）：message/questionnaire 的 ref_id 瞎猜必须被拦且
/// 错误信息带自纠指引（id 标注来源）；attachment/parser_output 无 id 体系不校验
#[tokio::test]
async fn requirement_write_validates_source_ref_authenticity() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let reg = ToolRegistry::v1();
    let project_id = 990_005;
    let ctx = ctx_with_db(project_id, &db);
    crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("挂接基线 #1");

    // message ref_id 瞎猜 → error + [msg:id] 标注指引
    let res = reg
        .get("requirement_write")
        .expect("工具应存在")
        .call(
            json!({
                "op": "add",
                "title": "溯源校验",
                "story": "作为测试，想要校验，以便防编造",
                "acceptance_criteria": [],
                "rationale": "客户原话",
                "sources": [{"kind": "message", "ref_id": 1, "quote": "原话"}]
            }),
            &ctx,
        )
        .await;
    assert!(res.is_error, "message 假引用应被拦：{}", res.content);
    assert!(
        res.content.contains("[msg:id]"),
        "错误应指引 [msg:id] 标注：{}",
        res.content
    );

    // questionnaire ref_id 瞎猜 → error + 【问卷轮 id】标注指引
    let res = reg
        .get("requirement_write")
        .expect("工具应存在")
        .call(
            json!({
                "op": "add",
                "title": "溯源校验",
                "story": "作为测试，想要校验，以便防编造",
                "acceptance_criteria": [],
                "rationale": "客户原话",
                "sources": [{"kind": "questionnaire", "ref_id": 1, "quote": "答案"}]
            }),
            &ctx,
        )
        .await;
    assert!(res.is_error, "questionnaire 假引用应被拦：{}", res.content);
    assert!(
        res.content.contains("【问卷轮"),
        "错误应指引问卷摘要的【问卷轮 id】标注：{}",
        res.content
    );

    // attachment ref_id=0（无 id 体系，quote 承载路径）→ 通过校验写入成功
    let res = reg
        .get("requirement_write")
        .expect("工具应存在")
        .call(
            json!({
                "op": "add",
                "title": "溯源校验",
                "story": "作为测试，想要校验，以便防编造",
                "acceptance_criteria": [],
                "rationale": "客户原话",
                "sources": [{"kind": "attachment", "ref_id": 0, "quote": "uploads/需求.xlsx：要能导出"}]
            }),
            &ctx,
        )
        .await;
    assert!(
        !res.is_error,
        "attachment 无 id 校验应放行：{}",
        res.content
    );
}

/// requirement_query：列表模式 + 详情模式（含溯源 quote）
#[tokio::test]
async fn requirement_query_lists_and_details_with_sources() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let reg = ToolRegistry::v1();
    let project_id = 990_003;
    let ctx = ctx_with_db(project_id, &db);
    crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("挂接基线 #1");

    // kind=message 溯源经真实性校验：先落一条真实用户消息并引用其 id
    let msg_id = crate::shared::models::base::next_id();
    crate::shared::models::chat_message::ActiveModel {
        id: Set(msg_id),
        project_id: Set(project_id),
        role: Set(crate::shared::models::chat_message::MessageRole::User),
        content: Set(json!([{ "type": "text", "text": "我要导 Excel" }])),
        run_id: Set(None),
        batch: Set(None),
        turn: Set(None),
        created_at: Set(crate::shared::models::base::now_millis()),
    }
    .insert(&*db)
    .await
    .expect("建用户消息");

    let write = reg
        .get("requirement_write")
        .expect("工具应存在")
        .call(
            json!({
                "op": "add",
                "title": "导出报表",
                "story": "作为操作员，想要导出报表，以便上报",
                "acceptance_criteria": ["Given 有数据 When 导出 Then 生成 Excel"],
                "rationale": "客户原话",
                "sources": [{"kind": "message", "ref_id": msg_id, "quote": "我要导 Excel"}]
            }),
            &ctx,
        )
        .await;
    assert!(!write.is_error, "写入应成功：{}", write.content);
    let rid = {
        let v: serde_json::Value =
            serde_json::from_str(write.content.lines().next().expect("JSON 行")).expect("解析");
        v["requirementId"].as_i64().expect("requirementId")
    };

    // 详情模式：含 sources quote
    let res = reg
        .get("requirement_query")
        .expect("工具应存在")
        .call(json!({"requirement_id": rid}), &ctx)
        .await;
    assert!(!res.is_error, "详情应成功：{}", res.content);
    assert!(
        res.content.contains("我要导 Excel"),
        "详情含溯源 quote：{}",
        res.content
    );

    // 列表模式：含条目标题与状态
    let res = reg
        .get("requirement_query")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(!res.is_error, "列表应成功：{}", res.content);
    assert!(
        res.content.contains("导出报表"),
        "列表含标题：{}",
        res.content
    );
}

/// baseline_query scope=active 无 open 基线 → ok 引导文本（模型据此判断是否新开周期）
#[tokio::test]
async fn baseline_query_active_without_open_baseline_is_guided_ok() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let reg = ToolRegistry::v1();
    let ctx = ctx_with_db(990_004, &db);
    let res = reg
        .get("baseline_query")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(!res.is_error, "无基线是正常状态不是错误：{}", res.content);
    assert!(
        res.content.contains("无 open 基线"),
        "引导文案：{}",
        res.content
    );
}

/// ask_user purpose 透传：SuspendSnapshot.purpose 正确（runner snapshot_from_call）
#[tokio::test]
async fn ask_user_purpose_propagates_into_suspend_snapshot() {
    let sc = SuspendedCall {
        tool_use_id: "call-1".to_string(),
        tool_name: "ask_user".to_string(),
        args: json!({
            "purpose": "baseline_seal",
            "questions": [{"text": "确认定稿？"}]
        }),
    };
    let snap = snapshot_from_call(&sc);
    assert_eq!(snap.purpose, RoundPurpose::BaselineSeal);

    // 缺省 purpose → ask
    let sc_default = SuspendedCall {
        tool_use_id: "call-2".to_string(),
        tool_name: "ask_user".to_string(),
        args: json!({"questions": [{"text": "普通提问"}]}),
    };
    let snap = snapshot_from_call(&sc_default);
    assert_eq!(snap.purpose, RoundPurpose::Ask);

    // ask_user 工具本身返回 suspend 结果（普通提问无需门禁，db 未注入也放行）
    let reg = ToolRegistry::v1();
    let ctx = ToolContext {
        session_id: "s".to_string(),
        project_id: 1,
        workspace: PathBuf::from("/tmp"),
        batch: 1,
        turn: 1,
        db: None,
        run_id: None,
        llm: None,
        prototype_build: None,
    };
    let res = reg
        .get("ask_user")
        .expect("工具应存在")
        .call(json!({"questions": [{"text": "确认定稿？"}]}), &ctx)
        .await;
    assert!(res.suspended, "ask_user 普通提问应挂起");
    assert!(!res.is_error);
}

/// 基线七维审计构造（gap 种子用）：全 closed 挂真实证据，identity 维可带缺口
pub(crate) fn seven_closed_with_gap(
    evidence: Vec<i64>,
    gap: Option<(&str, &str)>,
) -> Vec<DimensionAudit> {
    audit_domain::AUDIT_DIMENSIONS
        .iter()
        .map(|(k, _, _)| DimensionAudit {
            key: k,
            status: DimensionStatus::Closed,
            evidence_ids: evidence.clone(),
            gaps: if *k == "identity" {
                gap.map(|(d, s)| {
                    vec![GapDraft {
                        description: d.to_string(),
                        suggestion: s.to_string(),
                    }]
                })
                .unwrap_or_default()
            } else {
                vec![]
            },
        })
        .collect()
}

/// ask_user(baseline_seal) 发起侧软提示（ADR-014 修订）：NoAudit/OpenGaps 不再拦截
/// 出卷（判定收口在 baseline_seal 工具内联审计），只在出卷摘要附完整性提示；
/// AllClosed 放行且无提示
#[tokio::test]
async fn ask_user_baseline_seal_soft_hint_instead_of_gate_reject() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let reg = ToolRegistry::v1();
    let project_id = 990_010;
    let ctx = ctx_with_db(project_id, &db);
    let baseline = crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let seal_args = || {
        json!({
            "purpose": "baseline_seal",
            "questions": [{"text": "确认定稿？"}]
        })
    };
    let tool = reg.get("ask_user").expect("工具应存在");

    // 1. 无审计 → 放行出卷（suspend），摘要附"尚无审计"提示
    let res = tool.call(seal_args(), &ctx).await;
    assert!(res.suspended, "软门禁下无审计仍应放行出卷：{}", res.content);
    assert!(!res.is_error);
    assert!(
        res.content.contains("尚无完整性审计记录"),
        "提示文案：{}",
        res.content
    );

    // 2. 有审计但存在 open 缺口 → 放行出卷，摘要附缺口清单（维度名 + 描述 + 建议）
    let r1 = seed_gate_req(
        &db,
        project_id,
        baseline.id,
        crate::shared::models::requirement::RequirementStatus::Confirmed,
    )
    .await;
    let dims = seven_closed_with_gap(vec![r1], Some(("缺账号体系", "要不要登录？")));
    audit_domain::record_audit(&db, project_id, Some(baseline.id), 1, 1, 1, &dims, "")
        .await
        .expect("种带缺口审计");
    let res = tool.call(seal_args(), &ctx).await;
    assert!(
        res.suspended,
        "软门禁下 OpenGaps 仍应放行出卷：{}",
        res.content
    );
    assert!(!res.is_error);
    assert!(
        res.content.contains("[身份权限]"),
        "提示含维度名：{}",
        res.content
    );
    assert!(
        res.content.contains("缺账号体系"),
        "提示含描述：{}",
        res.content
    );
    assert!(
        res.content.contains("要不要登录"),
        "提示含建议提问：{}",
        res.content
    );

    // 3. 缺口闭合 → AllClosed 放行出卷且无提示
    let gaps = crate::shared::models::gap_item::Entity::find()
        .filter(crate::shared::models::gap_item::Column::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查缺口");
    assert_eq!(gaps.len(), 1);
    audit_domain::close_gap(&db, gaps[0].id, "本期不做，用户已确认")
        .await
        .expect("闭合缺口");
    let res = tool.call(seal_args(), &ctx).await;
    assert!(res.suspended, "AllClosed 应放行出卷：{}", res.content);
    assert!(!res.is_error);
    assert!(
        !res.content.contains("完整性提示"),
        "全闭合不应附提示：{}",
        res.content
    );
}

/// 种一条未删条目（证据 id 真实性校验要求）
pub(crate) async fn seed_gate_req(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    baseline_id: i64,
    status: crate::shared::models::requirement::RequirementStatus,
) -> i64 {
    use crate::shared::models::base::{next_id, now_millis};
    use crate::shared::models::requirement::ActiveModel as ReqActive;
    use sea_orm::{ActiveModelTrait, Set};
    let now = now_millis();
    let id = next_id();
    ReqActive {
        id: Set(id),
        project_id: Set(project_id),
        title: Set("库存盘点".to_string()),
        story: Set("作为仓库管理员，想要盘点库存，以便月底对账".to_string()),
        acceptance_criteria: Set(json!(["Given 有库存 When 盘点 Then 生成报告"])),
        status: Set(status),
        version: Set(1),
        baseline_id: Set(baseline_id),
        origin_id: Set(id),
        deleted_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("插条目")
    .id
}

/// db 未注入（纯内存场景）→ 基线工具返回 error 结果而非 panic
#[tokio::test]
async fn baseline_tools_error_without_db_injection() {
    let reg = ToolRegistry::v1();
    let ctx = ToolContext {
        session_id: "s".to_string(),
        project_id: 1,
        workspace: PathBuf::from("/tmp"),
        batch: 1,
        turn: 1,
        db: None,
        run_id: None,
        llm: None,
        prototype_build: None,
    };
    for name in [
        "baseline_create",
        "baseline_query",
        "requirement_query",
        "requirement_write",
    ] {
        let res = reg
            .get(name)
            .expect("工具应存在")
            .call(json!({}), &ctx)
            .await;
        assert!(
            res.is_error,
            "{name} 无 db 应返回 error 结果：{}",
            res.content
        );
    }
}

/// 引用 Arc 保持编译器对 Send/Sync 的静态校验（工具在线程间共享）
#[test]
fn registry_is_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Arc<ToolRegistry>>();
}

// ── baseline_seal 工具（ADR-011/015 修订：单一收口点 = 闭合触发点内联审计）──

use crate::shared::workspace_fs::WorkspaceFs;

/// 带活体库 + mock 审计者的 ctx（run_id 固定 777，供收口审计跳过信号断言）
async fn ctx_with_llm(
    project_id: i64,
    db: &sea_orm::DatabaseConnection,
    mock: MockProvider,
    ws_root: &std::path::Path,
) -> ToolContext {
    let llm = crate::test::common::test_resolver(db, Arc::new(mock)).await;
    ToolContext {
        session_id: "s-test".to_string(),
        project_id,
        workspace: ws_root.to_path_buf(),
        batch: 1,
        turn: 1,
        db: Some(db.clone()),
        run_id: Some(777),
        llm: Some(llm),
        prototype_build: None,
    }
}

/// 种已提交的定稿确认卷（工具前置校验的对象；run_id 固定 777）
pub(crate) async fn seed_submitted_seal_round(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    baseline_id: i64,
) -> i64 {
    let now = crate::shared::models::base::now_millis();
    crate::shared::models::questionnaire_round::ActiveModel {
        id: Set(crate::shared::models::base::next_id()),
        project_id: Set(project_id),
        run_id: Set(777),
        batch: Set(1),
        turn: Set(Some(1)),
        summary: Set(None),
        status: Set(crate::shared::models::questionnaire_round::RoundStatus::Submitted),
        tool_use_ids: Set(json!([])),
        purpose: Set(RoundPurpose::BaselineSeal),
        baseline_id: Set(Some(baseline_id)),
        created_at: Set(now),
        submitted_at: Set(Some(now)),
    }
    .insert(db)
    .await
    .expect("种定稿确认卷")
    .id
}

/// 审计 JSON 文本（七维全 closed 挂真实证据）
pub(crate) fn audit_text_all_closed(evidence: Vec<i64>) -> String {
    let dims: Vec<serde_json::Value> = audit_domain::AUDIT_DIMENSIONS
        .iter()
        .map(|(k, _, _)| json!({"key": k, "status": "closed", "evidenceIds": evidence, "gaps": []}))
        .collect();
    json!({"summary": "七维全闭合", "dimensions": dims}).to_string()
}

/// 审计 JSON 文本（1 维 closed + 1 维带缺口 + 其余 blank 带缺口）
fn audit_text_with_gaps(evidence: Vec<i64>, gap_desc: &str) -> String {
    let dims: Vec<serde_json::Value> = audit_domain::AUDIT_DIMENSIONS
        .iter()
        .enumerate()
        .map(|(i, (k, _, _))| {
            if i == 0 {
                json!({"key": k, "status": "closed", "evidenceIds": evidence, "gaps": []})
            } else if i == 1 {
                json!({"key": k, "status": "blank", "evidenceIds": [],
                    "gaps": [{"description": gap_desc, "suggestion": "请补充"}]})
            } else {
                json!({"key": k, "status": "blank", "evidenceIds": [],
                    "gaps": [{"description": format!("{k} 维缺口"), "suggestion": "请补充"}]})
            }
        })
        .collect();
    json!({"summary": "存在缺口", "dimensions": dims}).to_string()
}

/// 登记齐五类产物（走 artifact_registry 真实工具路径）
pub(crate) async fn register_all_artifacts(
    project_id: i64,
    db: &sea_orm::DatabaseConnection,
    ws_root: &std::path::Path,
) {
    let ws = WorkspaceFs::open(ws_root, project_id);
    // ctx.workspace 必须与写入用的派生根一致（open 会挂 project-{id} 一层）
    let ws_root = ws.project_root().to_path_buf();
    for t in ["srs", "prd", "user_story", "use_case_set", "acceptance"] {
        let path = format!("docs/{t}.md");
        ws.write(&path, format!("# {t}").as_bytes())
            .await
            .expect("写产物源文件");
        let ctx = ToolContext {
            session_id: "s-test".to_string(),
            project_id,
            workspace: ws_root.clone(),
            batch: 1,
            turn: 1,
            db: Some(db.clone()),
            run_id: Some(777),
            llm: None,
            prototype_build: None,
        };
        let res = ToolRegistry::v1()
            .get("artifact_registry")
            .expect("工具应存在")
            .call(json!({"path": path, "artifact_type": t}), &ctx)
            .await;
        assert!(!res.is_error, "登记 {t} 应成功：{}", res.content);
    }
}

/// 无已提交确认卷 → 拒绝（定稿权守卫：模型凭空调用被挡）
#[tokio::test]
async fn baseline_seal_rejects_without_submitted_confirm_round() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = crate::shared::models::base::next_id();
    let baseline = crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    seed_gate_req(
        &db,
        project_id,
        baseline.id,
        crate::shared::models::requirement::RequirementStatus::Drafted,
    )
    .await;
    let ws_root = std::env::temp_dir().join(format!("fde-seal-tool-{project_id}"));
    let ctx = ctx_with_llm(project_id, &db, MockProvider::new(vec![]), &ws_root).await;

    let res = ToolRegistry::v1()
        .get("baseline_seal")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(res.is_error, "无确认卷应拒绝：{}", res.content);
    assert!(
        res.content.contains("未找到已提交的定稿确认卷"),
        "守卫文案：{}",
        res.content
    );
    std::fs::remove_dir_all(&ws_root).ok();
}

/// 有确认卷但审计存在缺口 → 阻断 + 返回缺口清单（审计落库、基线仍 open）；
/// 缺口清单即行动清单，模型补条目/发问卷消化后可重调（覆盖面问题，非确认权问题）
#[tokio::test]
async fn baseline_seal_blocks_when_audit_has_gaps() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = crate::shared::models::base::next_id();
    let baseline = crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let r1 = seed_gate_req(
        &db,
        project_id,
        baseline.id,
        crate::shared::models::requirement::RequirementStatus::Confirmed,
    )
    .await;
    seed_submitted_seal_round(&db, project_id, baseline.id).await;
    let ws_root = std::env::temp_dir().join(format!("fde-seal-tool-{project_id}"));
    let ctx = ctx_with_llm(
        project_id,
        &db,
        MockProvider::new(vec![step_text(&audit_text_with_gaps(
            vec![r1],
            "缺账号体系",
        ))]),
        &ws_root,
    )
    .await;

    let res = ToolRegistry::v1()
        .get("baseline_seal")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(res.is_error, "审计有缺口应阻断：{}", res.content);
    assert!(
        res.content.contains("完整性门禁未通过"),
        "阻断文案：{}",
        res.content
    );
    assert!(
        res.content.contains("缺账号体系"),
        "缺口清单进对话：{}",
        res.content
    );
    assert!(
        res.content.contains("发问卷确认"),
        "缺口消化指引（补条目或发问卷）：{}",
        res.content
    );
    assert!(
        !res.content.contains("尚有未确认的需求"),
        "OpenGaps 不走确认权文案：{}",
        res.content
    );

    // 审计已落库但未全闭合 → 收口审计跳过信号不置位
    assert!(
        !audit_domain::run_audit_all_closed(&*db, project_id, 777)
            .await
            .expect("查跳过信号"),
        "缺口审计不应触发跳过"
    );
    let b = crate::shared::models::baseline::Entity::find_by_id(baseline.id)
        .one(&*db)
        .await
        .expect("查基线")
        .expect("存在");
    assert_eq!(
        b.status,
        crate::shared::models::baseline::BaselineStatus::Open
    );
    std::fs::remove_dir_all(&ws_root).ok();
}

/// 审计全闭合 → seal 事务（条目 baselined + 快照冻结）+ 跳过信号置位 +
/// 重复调用被 active 基线守卫拒绝（幂等）
#[tokio::test]
async fn baseline_seal_seals_and_sets_skip_audit_signal() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = crate::shared::models::base::next_id();
    let baseline = crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let r1 = seed_gate_req(
        &db,
        project_id,
        baseline.id,
        crate::shared::models::requirement::RequirementStatus::Confirmed,
    )
    .await;
    seed_submitted_seal_round(&db, project_id, baseline.id).await;
    let ws_root = std::env::temp_dir().join(format!("fde-seal-tool-{project_id}"));
    register_all_artifacts(project_id, &db, &ws_root).await;
    let ctx = ctx_with_llm(
        project_id,
        &db,
        MockProvider::new(vec![step_text(&audit_text_all_closed(vec![r1]))]),
        &ws_root,
    )
    .await;

    let res = ToolRegistry::v1()
        .get("baseline_seal")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(!res.is_error, "全闭合应定稿：{}", res.content);
    assert!(
        res.content.contains("基线已定稿"),
        "定稿文案：{}",
        res.content
    );

    let b = crate::shared::models::baseline::Entity::find_by_id(baseline.id)
        .one(&*db)
        .await
        .expect("查基线")
        .expect("存在");
    assert_eq!(
        b.status,
        crate::shared::models::baseline::BaselineStatus::Sealed
    );
    assert_eq!(b.snapshot.as_array().expect("快照").len(), 1);

    // 收口审计跳过信号置位（runner Completed 分支据此跳过 run_audit）
    assert!(
        audit_domain::run_audit_all_closed(&*db, project_id, 777)
            .await
            .expect("查跳过信号"),
        "AllClosed 内联审计应触发跳过"
    );

    // 重复调用 → 基线已 sealed，活跃 open 基线守卫拒绝（幂等）
    let res = ToolRegistry::v1()
        .get("baseline_seal")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(res.is_error, "已 sealed 应拒绝：{}", res.content);
    assert!(
        res.content.contains("无 open 基线"),
        "幂等文案：{}",
        res.content
    );
    std::fs::remove_dir_all(&ws_root).ok();
}

/// 审计通过但条目未全 confirmed → seal 事务拒绝（UnconfirmedItems）走同一阻断
/// 交互：NOTIFY seal_blocked + 固定等待指令（不暴露守卫细节引导模型代行确认）
#[tokio::test]
async fn baseline_seal_fails_on_unconfirmed_items() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = crate::shared::models::base::next_id();
    let baseline = crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    let r1 = seed_gate_req(
        &db,
        project_id,
        baseline.id,
        crate::shared::models::requirement::RequirementStatus::Drafted,
    )
    .await;
    seed_submitted_seal_round(&db, project_id, baseline.id).await;
    let ws_root = std::env::temp_dir().join(format!("fde-seal-tool-{project_id}"));
    register_all_artifacts(project_id, &db, &ws_root).await;
    let ctx = ctx_with_llm(
        project_id,
        &db,
        MockProvider::new(vec![step_text(&audit_text_all_closed(vec![r1]))]),
        &ws_root,
    )
    .await;

    let res = ToolRegistry::v1()
        .get("baseline_seal")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(res.is_error, "未确认条目应拒绝：{}", res.content);
    assert!(
        res.content.contains("尚有未确认的需求"),
        "固定等待指令：{}",
        res.content
    );
    assert!(
        !res.content.contains("未确认条目，全部"),
        "守卫细节不再进对话：{}",
        res.content
    );
    let b = crate::shared::models::baseline::Entity::find_by_id(baseline.id)
        .one(&*db)
        .await
        .expect("查基线")
        .expect("存在");
    assert_eq!(
        b.status,
        crate::shared::models::baseline::BaselineStatus::Open
    );
    std::fs::remove_dir_all(&ws_root).ok();
}
