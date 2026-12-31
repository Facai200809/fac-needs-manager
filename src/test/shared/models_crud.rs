//! models_crud：八表基本读写（FDE_TEST_DATABASE_URL 活体库）

use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde_json::json;

use crate::shared::models::agent_run;
use crate::shared::models::agent_run_job::{ActiveModel as JobActive, JobKind, JobStatus};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::baseline::{self, BaselineStatus};
use crate::shared::models::chat_message::{ActiveModel as MsgActive, MessageRole};
use crate::shared::models::clarification::{ActiveModel as ClaActive, ClarificationStatus};
use crate::shared::models::project::ActiveModel as ProjActive;
use crate::shared::models::requirement::{ActiveModel as ReqActive, RequirementStatus};
use crate::shared::models::requirement_source::{ActiveModel as SrcActive, SourceKind};
use crate::test::common::connect_test_db;

#[tokio::test]
async fn eight_tables_basic_crud() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let now = now_millis();

    // project
    let proj = ProjActive {
        id: Set(next_id()),
        name: Set("CRUD 测试项目".to_string()),
        description: Set("八表读写冒烟".to_string()),
        created_at: Set(now),
        updated_at: Set(now),
        deleted_at: Set(None),
        mode: Set(crate::shared::interview_domain::MODE_QUESTIONNAIRE.to_string()),
        speaker_map: Set(None),
    }
    .insert(&*db)
    .await
    .expect("插入 projects");
    let loaded = crate::shared::models::project::Entity::find_by_id(proj.id)
        .one(&*db)
        .await
        .expect("查询 projects")
        .expect("应存在");
    assert_eq!(loaded.name, "CRUD 测试项目");

    // requirement
    let req = ReqActive {
        id: Set(next_id()),
        project_id: Set(proj.id),
        title: Set("进销存".to_string()),
        story: Set("作为仓库管理员，想要盘点库存，以便月底对账".to_string()),
        acceptance_criteria: Set(
            json!([{ "given": "有库存", "when": "盘点", "then": "生成报告" }]),
        ),
        status: Set(RequirementStatus::Drafted),
        version: Set(1),
        baseline_id: Set(0),
        origin_id: Set(0),
        deleted_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("插入 requirements");
    assert_eq!(
        crate::shared::models::requirement::Entity::find_by_id(req.id)
            .one(&*db)
            .await
            .expect("查询 requirements")
            .expect("应存在")
            .status,
        RequirementStatus::Drafted
    );

    // clarification
    let cla = ClaActive {
        id: Set(next_id()),
        requirement_id: Set(req.id),
        question: Set("盘点频率？".to_string()),
        options: Set(Some(json!(["每日", "每周", "每月"]))),
        answer: Set(None),
        status: Set(ClarificationStatus::Open),
        created_at: Set(now),
        answered_at: Set(None),
    }
    .insert(&*db)
    .await
    .expect("插入 clarifications");
    assert_eq!(cla.status, ClarificationStatus::Open);

    // requirement_source
    let src = SrcActive {
        id: Set(next_id()),
        requirement_id: Set(req.id),
        kind: Set(SourceKind::Message),
        ref_id: Set(proj.id),
        quote: Set(Some("我想要进销存".to_string())),
        created_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("插入 requirement_sources");
    assert_eq!(src.kind, SourceKind::Message);

    // baseline
    let bl = baseline::ActiveModel {
        id: Set(next_id()),
        project_id: Set(proj.id),
        version_no: Set(1),
        snapshot: Set(json!([{ "id": req.id }])),
        diff_from: Set(None),
        status: Set(BaselineStatus::Open),
        created_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("插入 baselines");
    assert_eq!(bl.version_no, 1);

    // chat_message
    let msg = MsgActive {
        id: Set(next_id()),
        project_id: Set(proj.id),
        role: Set(MessageRole::User),
        content: Set(json!([{ "type": "text", "text": "我要进销存" }])),
        run_id: Set(None),
        batch: Set(Some(1)),
        turn: Set(None),
        created_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("插入 chat_messages");
    assert_eq!(msg.batch, Some(1));

    // agent_run
    let run = agent_run::ActiveModel {
        id: Set(next_id()),
        project_id: Set(proj.id),
        status: Set("running".to_string()),
        batch: Set(1),
        turn: Set(0),
        total_turns: Set(24),
        cost_cny: Set(0.0),
        state: Set(None),
        summary: Set(None),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("插入 agent_runs");

    // agent_run_job
    let job = JobActive {
        id: Set(next_id()),
        project_id: Set(proj.id),
        kind: Set(JobKind::Start),
        payload: Set(Some(json!({"content": "hi", "batch": 1}))),
        status: Set(JobStatus::Pending),
        claimed_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("插入 agent_run_jobs");
    assert_eq!(job.kind, JobKind::Start);

    // 关联查询：run 状态回写
    let mut update = agent_run::ActiveModel::from(
        agent_run::Entity::find_by_id(run.id)
            .one(&*db)
            .await
            .expect("查询 run")
            .expect("run 存在"),
    );
    update.status = Set("waiting".to_string());
    update.update(&*db).await.expect("更新 run 状态");
    let updated = agent_run::Entity::find_by_id(run.id)
        .one(&*db)
        .await
        .expect("复查 run")
        .expect("run 存在");
    assert_eq!(updated.status, "waiting");
}
