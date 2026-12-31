//! prototype_run：worker prototype job 分支（装配 / 收口登记 / 预算 / 迭代桩 / 消息隔离）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::worker::runner::run_prototype_job
//!
//! - 分支装配：run batch=0、registry 单工具（specs 仅 workspace_files）、系统提示词
//!   含 PRD 全文与两段索引、种子落盘 _seeds/
//! - 完成收口登记：模型写 prototype_work/ → run completed + artifacts prototype 行
//! - 预算收口：max-turns 耗尽 → budget_exhausted（不登记）
//! - 迭代桩：payload.instruction=Some → job failed（占位桩生效）
//! - 消息隔离：prototype run 消息 batch=0；聊天历史 GET /chat 不含 batch=0 行

use std::pin::Pin;
use std::sync::{Arc, Mutex};

use futures::Stream;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;
use tower::ServiceExt;

use crate::agent::provider::{LlmProvider, StreamEvent};
use crate::agent::tools::ToolSpec;
use crate::shared::models::agent_run::{Column as RunColumn, Entity as RunEntity};
use crate::shared::models::artifact::{
    ArtifactType, Column as ArtifactColumn, Entity as ArtifactEntity,
};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::chat_message::{Column as MsgColumn, Entity as MsgEntity};
use crate::shared::models::project;
use crate::shared::queue::JobQueue;
use crate::shared::schema::chat::ConversationHistory;
use crate::shared::workspace_fs::WorkspaceFs;
use crate::test::common::{MockQueue, connect_test_db, step_text};
use crate::worker::runner::{WorkerDeps, run_one};

/// 录制型 Mock provider：记录每次调用的 system 提示词与工具规格清单，
/// 并按序回放预置步骤（分支装配断言用）
struct RecordingProvider {
    steps: Mutex<Vec<Vec<StreamEvent>>>,
    call_idx: Mutex<usize>,
    system_prompts: Mutex<Vec<String>>,
    tool_names: Mutex<Vec<Vec<String>>>,
}

impl RecordingProvider {
    fn new(steps: Vec<Vec<StreamEvent>>) -> Self {
        Self {
            steps: Mutex::new(steps),
            call_idx: Mutex::new(0),
            system_prompts: Mutex::new(Vec::new()),
            tool_names: Mutex::new(Vec::new()),
        }
    }

    fn call_count(&self) -> usize {
        self.tool_names
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    fn first_system(&self) -> String {
        self.system_prompts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .first()
            .cloned()
            .expect("至少一次调用")
    }

    fn first_tools(&self) -> Vec<String> {
        self.tool_names
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .first()
            .cloned()
            .expect("至少一次调用")
    }
}

fn next_step(steps: &Mutex<Vec<Vec<StreamEvent>>>, idx: &Mutex<usize>) -> Vec<StreamEvent> {
    let mut guard = idx.lock().unwrap_or_else(|e| e.into_inner());
    let i = *guard;
    *guard += 1;
    drop(guard);
    steps
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(i)
        .cloned()
        .unwrap_or_else(|| {
            vec![
                StreamEvent::TextDelta("(mock 无更多步骤)".to_string()),
                StreamEvent::End {
                    stop_reason: "end_turn".to_string(),
                    prompt_tokens: 10,
                    completion_tokens: 10,
                },
            ]
        })
}

#[async_trait::async_trait]
impl LlmProvider for RecordingProvider {
    async fn chat_stream(
        &self,
        history: &ConversationHistory,
        tools: &[ToolSpec],
    ) -> anyhow::Result<Pin<Box<dyn Stream<Item = StreamEvent> + Send>>> {
        self.system_prompts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(
                history
                    .iter()
                    .filter(|m| m.role == crate::shared::schema::chat::MessageRole::System)
                    .map(|m| m.text()),
            );
        self.tool_names
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(tools.iter().map(|t| t.name.clone()).collect());
        let step = next_step(&self.steps, &self.call_idx);
        Ok(Box::pin(futures::stream::iter(step)))
    }
}

/// workspace_files 写文件步骤（模型落笔原型页面）
fn step_write(path: &str, content: &str) -> Vec<StreamEvent> {
    vec![
        StreamEvent::ToolUse(crate::shared::schema::chat::ToolCall {
            id: format!("call-{path}"),
            name: "workspace_files".to_string(),
            args: json!({ "action": "write", "path": path, "content": content }),
        }),
        StreamEvent::End {
            stop_reason: "tool_use".to_string(),
            prompt_tokens: 10,
            completion_tokens: 10,
        },
    ]
}

/// 恒定工具调用步骤（预算耗尽用：每轮都调工具直到预算打满）
fn step_tool_loop() -> Vec<StreamEvent> {
    vec![
        StreamEvent::ToolUse(crate::shared::schema::chat::ToolCall {
            id: format!("call-loop-{}", next_id()),
            name: "workspace_files".to_string(),
            args: json!({ "action": "list" }),
        }),
        StreamEvent::End {
            stop_reason: "tool_use".to_string(),
            prompt_tokens: 10,
            completion_tokens: 10,
        },
    ]
}

async fn seed_project(db: &sea_orm::DatabaseConnection, project_id: i64) -> i64 {
    let now = now_millis();
    project::ActiveModel {
        id: Set(project_id),
        name: Set("原型 run 测试".to_string()),
        description: Set(String::new()),
        created_at: Set(now),
        updated_at: Set(now),
        mode: Set(crate::shared::interview_domain::MODE_QUESTIONNAIRE.to_string()),
        speaker_map: Set(None),
        deleted_at: Set(None),
    }
    .insert(db)
    .await
    .expect("建项目");
    let b = crate::shared::baseline_domain::ensure_initial_baseline(&*db, project_id)
        .await
        .expect("基线 #1");
    crate::test::common::seed_all_artifacts(db, project_id).await;
    crate::test::common::seed_all_closed_audit(db, project_id, b.id).await;
    crate::shared::baseline_domain::seal_baseline(db, project_id, b.id)
        .await
        .expect("定稿");
    b.id
}

fn proto_job(
    project_id: i64,
    baseline_id: i64,
    instruction: Option<&str>,
) -> crate::shared::models::agent_run_job::Model {
    use crate::shared::models::agent_run_job::{JobKind, JobStatus};
    let now = now_millis();
    crate::shared::models::agent_run_job::Model {
        id: next_id(),
        project_id,
        kind: JobKind::Prototype,
        payload: Some(json!({
            "baselineId": baseline_id,
            "instruction": instruction,
        })),
        status: JobStatus::Pending,
        claimed_at: None,
        created_at: now,
        updated_at: now,
    }
}

/// 分支装配 + 完成收口登记：batch=0 run、单工具 registry、提示词含 PRD/索引、
/// 种子落盘、完成后 artifacts 出现 prototype 行、job complete
#[tokio::test]
async fn prototype_job_runs_and_registers_artifact() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    // workspace 与 seed_all_artifacts fixture 同根（PRD 等产物文件登记自该根目录）
    let project_id = next_id();
    // workspace 与 seed_all_artifacts fixture 同根（PRD 等产物文件登记自该根目录）
    let ws_root = std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}"));
    let baseline_id = seed_project(&db, project_id).await;

    let provider = Arc::new(RecordingProvider::new(vec![
        step_write("prototype_work/index.html", "<html>入口</html>"),
        step_write("prototype_work/assets/app.css", "body{}"),
        step_text("已生成 1 页原型，覆盖全部条目"),
    ]));
    let llm = crate::test::common::test_resolver(&db, provider.clone()).await;
    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let queue = Arc::new(MockQueue::new());
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg: cfg.clone(),
        llm,
    };
    let job = proto_job(project_id, baseline_id, None);

    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    // job 收口：complete
    assert!(queue.completed().contains(&job.id), "job 应标记完成");
    assert!(queue.failed().is_empty());

    // run：batch=0 + completed
    let run = RunEntity::find()
        .filter(RunColumn::ProjectId.eq(project_id))
        .filter(RunColumn::Batch.eq(0i32))
        .one(&*db)
        .await
        .expect("查 run")
        .expect("run 行存在");
    assert_eq!(run.status, "completed");

    // registry 单工具：specs 仅 workspace_files
    let tools = provider.first_tools();
    assert_eq!(
        tools,
        vec!["workspace_files".to_string()],
        "prototype 单工具"
    );

    // 系统提示词：PRD 全文（seed_all_artifacts 种子内容"种子内容"）+ 两段索引 + 种子路径
    let prompt = provider.first_system();
    assert!(prompt.contains("种子内容"), "PRD 全文必须拼入系统提示词");
    assert!(prompt.contains("【需求条目索引"), "条目索引段在场");
    assert!(prompt.contains("【其余产物索引"), "产物索引段在场");
    assert!(prompt.contains("prototype_work"), "落笔目录");
    assert!(prompt.contains("_seeds"), "种子路径指引");
    // Tabler 视觉基座纪律（ADR-023）
    assert!(
        prompt.contains("assets/css/tabler.min.css"),
        "资产引用约定在场"
    );
    assert!(prompt.contains("禁止自造类名"), "类名白名单硬约束在场");

    // 登记收口：assets 随 prototype_work/ 整体搬运进产物目录（产物自包含），
    // _seeds 是开工脚手架，搬运登记后不进原型产物目录；
    // "资产由系统直落"由 write_assets 单测覆盖（成功路径下源目录已整体搬运）
    let ws = WorkspaceFs::open(&ws_root, project_id);
    assert!(
        ws.exists("artifacts/prototype/baseline1/index.html")
            .await
            .expect("探测搬运目标"),
        "prototype_work/ 已搬运到 artifacts/prototype/baseline1/"
    );
    assert!(
        !ws.exists("artifacts/prototype/baseline1/_seeds")
            .await
            .expect("探测种子残留"),
        "种子目录不进原型产物目录"
    );
    assert!(
        ws.exists("artifacts/prototype/baseline1/assets/css/tabler.min.css")
            .await
            .expect("探测产物资产"),
        "assets 随搬运进产物目录（产物自包含）"
    );
    assert!(
        !ws.exists("prototype_work/index.html")
            .await
            .expect("探测源残留"),
        "源目录文件已整体搬运（空目录残留无害）"
    );

    // 完成收口登记：artifacts 出现 prototype 行
    let artifact = ArtifactEntity::find()
        .filter(ArtifactColumn::ProjectId.eq(project_id))
        .filter(ArtifactColumn::ArtifactType.eq(ArtifactType::Prototype))
        .one(&*db)
        .await
        .expect("查原型登记行")
        .expect("登记行存在");
    assert_eq!(artifact.baseline_id, baseline_id);
    assert!(
        artifact.relative_path.ends_with("baseline1/index.html"),
        "relative_path 指向入口：{}",
        artifact.relative_path
    );

    std::fs::remove_dir_all(&ws_root).ok();
    std::fs::remove_dir_all(std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}")))
        .ok();
}

/// 预算收口：max-turns 耗尽 → budget_exhausted（不登记原型）
#[tokio::test]
async fn prototype_job_budget_exhausted_does_not_register() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    // workspace 与 seed_all_artifacts fixture 同根（PRD 等产物文件登记自该根目录）
    let ws_root = std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}"));
    let baseline_id = seed_project(&db, project_id).await;

    // 每轮都调工具（预算打满）
    let provider = Arc::new(RecordingProvider::new(
        (0..5).map(|_| step_tool_loop()).collect(),
    ));
    let llm = crate::test::common::test_resolver(&db, provider.clone()).await;
    let mut cfg = (*crate::test::common::test_cfg(ws_root.clone())).clone();
    cfg.agent_max_turns = 1;
    let queue = Arc::new(MockQueue::new());
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg: Arc::new(cfg),
        llm,
    };
    let job = proto_job(project_id, baseline_id, None);

    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    // job 正常完成（预算耗尽是正常收口）
    assert!(
        queue.completed().contains(&job.id),
        "预算耗尽应 complete job"
    );
    assert!(queue.failed().is_empty());

    let run = RunEntity::find()
        .filter(RunColumn::ProjectId.eq(project_id))
        .filter(RunColumn::Batch.eq(0i32))
        .one(&*db)
        .await
        .expect("查 run")
        .expect("run 行存在");
    assert_eq!(run.status, "budget_exhausted");

    // 未登记原型（成果未收口不搬运）
    let rows = ArtifactEntity::find()
        .filter(ArtifactColumn::ProjectId.eq(project_id))
        .filter(ArtifactColumn::ArtifactType.eq(ArtifactType::Prototype))
        .all(&*db)
        .await
        .expect("查登记行");
    assert!(rows.is_empty(), "预算耗尽不得登记原型");

    std::fs::remove_dir_all(&ws_root).ok();
    std::fs::remove_dir_all(std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}")))
        .ok();
}

/// 迭代桩：payload.instruction=Some → job failed（占位桩生效，不建 run）
#[tokio::test]
async fn prototype_job_instruction_stub_fails() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    // workspace 与 seed_all_artifacts fixture 同根（PRD 等产物文件登记自该根目录）
    let ws_root = std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}"));
    let baseline_id = seed_project(&db, project_id).await;

    let provider = Arc::new(RecordingProvider::new(vec![step_text("不应被调用")]));
    let llm = crate::test::common::test_resolver(&db, provider.clone()).await;
    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let queue = Arc::new(MockQueue::new());
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg,
        llm,
    };
    let job = proto_job(project_id, baseline_id, Some("把列表页改成卡片式"));

    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    assert!(
        queue
            .failed()
            .iter()
            .any(|(id, r)| *id == job.id && r.contains("迭代")),
        "迭代指令应触发占位桩 fail job"
    );
    assert!(provider.call_count() == 0, "桩路径不应触发 LLM");

    // 不建 run
    let runs = RunEntity::find()
        .filter(RunColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查 run");
    assert!(runs.is_empty(), "迭代桩路径不建 run");

    std::fs::remove_dir_all(&ws_root).ok();
    std::fs::remove_dir_all(std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}")))
        .ok();
}

/// 消息隔离：prototype run 消息 batch=0；聊天历史 GET /chat 不含 batch=0 行
#[tokio::test]
async fn prototype_messages_isolated_from_chat() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    // workspace 与 seed_all_artifacts fixture 同根（PRD 等产物文件登记自该根目录）
    let ws_root = std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}"));
    let baseline_id = seed_project(&db, project_id).await;

    let provider = Arc::new(RecordingProvider::new(vec![
        step_write("prototype_work/index.html", "<html>x</html>"),
        step_text("完成"),
    ]));
    let llm = crate::test::common::test_resolver(&db, provider.clone()).await;
    let cfg = crate::test::common::test_cfg(ws_root.clone());
    let queue = Arc::new(MockQueue::new());
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg,
        llm,
    };
    let job = proto_job(project_id, baseline_id, None);
    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    // prototype run 消息 batch=0（assistant + tool 落库）
    let proto_msgs = MsgEntity::find()
        .filter(MsgColumn::ProjectId.eq(project_id))
        .filter(MsgColumn::Batch.eq(0i64))
        .all(&*db)
        .await
        .expect("查消息");
    assert!(
        proto_msgs
            .iter()
            .any(|m| m.role == crate::shared::models::chat_message::MessageRole::Assistant),
        "原型 run 消息照常落 chat_messages（batch=0）"
    );

    // 聊天历史 GET /chat：不含 batch=0 行
    let router = crate::gateway::build_router(crate::gateway::AppState {
        db: db.clone(),
        queue: queue.clone() as Arc<dyn JobQueue>,
        cfg: crate::test::common::test_cfg(ws_root.clone()),
    });
    let resp = router
        .oneshot(
            axum::http::Request::builder()
                .uri(format!("/api/projects/{project_id}/chat"))
                .body(axum::body::Body::empty())
                .expect("请求"),
        )
        .await
        .expect("响应");
    assert_eq!(resp.status(), axum::http::StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读体");
    let rows: serde_json::Value = serde_json::from_slice(&body).expect("JSON");
    for m in rows.as_array().expect("数组") {
        let batch = m["batch"].as_i64();
        assert_ne!(batch, Some(0), "聊天历史不得出现 batch=0 行");
    }

    std::fs::remove_dir_all(&ws_root).ok();
    std::fs::remove_dir_all(std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}")))
        .ok();
}
