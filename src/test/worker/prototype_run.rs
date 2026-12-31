//! prototype_run：worker prototype job 分支（脚手架落位 / 收口构建 / dist 登记 / 预算 /
//! 迭代桩 / 消息隔离）（FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::worker::runner::run_prototype_job
//!
//! - 装配 + 落位 + 登记：run batch=0、registry 双件（workspace_files + prototype_build，
//!   ADR-024）、提示词含 PRD 全文与两段索引 + registry 索引、mini 脚手架落位（排除项不落）、
//!   收口构建产物 dist 子树登记（源码留 workspace）
//! - 构建失败收口：假 npm 判构建失败 → run failed + EV_RUN_FAILED + job fail（不登记）
//! - 预算收口：max-turns 耗尽 → budget_exhausted（不登记）
//! - 迭代桩：payload.instruction=Some → job failed（占位桩生效）
//! - 消息隔离：prototype run 消息 batch=0；聊天历史 GET /chat 不含 batch=0 行
//!
//! 真实脚手架（300+ 文件）与 node 环境都不进测试：scaffold_root / npm_path 全部注入
//! fixture（mini 脚手架 + 假 npm 脚本），构建链路无外部依赖也能全量跑。

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::Stream;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;
use tower::ServiceExt;

use crate::agent::provider::{LlmProvider, StreamEvent};
use crate::agent::tools::ToolSpec;
use crate::shared::config::{AppConfig, PrototypeSection};
use crate::shared::events::EV_RUN_FAILED;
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
use crate::test::common::{MockQueue, cleanup_dir, connect_test_db, make_fake_npm, step_text, test_cfg};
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

/// 假 npm：ci 建 node_modules；run build 产 dist/index.html（构建链路的假承接者）
const FAKE_NPM_BUILD_OK: &str =
    "#!/bin/sh\nif [ \"$1\" = \"ci\" ]; then\n  mkdir -p node_modules\n  exit 0\nfi\n\
     mkdir -p dist\nprintf '<html>built</html>' > dist/index.html\n";

/// 假 npm：ci 照常，run build 报 TS 编译错并失败（收口构建失败通道）
const FAKE_NPM_BUILD_FAIL: &str =
    "#!/bin/sh\nif [ \"$1\" = \"ci\" ]; then\n  mkdir -p node_modules\n  exit 0\nfi\n\
     echo 'TS2304: Cannot find name Page' >&2\nexit 2\n";

/// mini 脚手架 fixture：真实脚手架 300+ 文件不进测试，只验证「拷贝/排除/构建/登记」四段机制；
/// node_modules / dist / .git 是排除项，落位后不得出现在 workspace
fn make_mini_scaffold(root: &Path) {
    let write = |rel: &str, body: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().expect("有父目录")).expect("建 fixture 目录");
        std::fs::write(&p, body).expect("写 fixture 文件");
    };
    write("package.json", r#"{"name":"mini-scaffold"}"#);
    write("registry-index.json", r#"{"components":[]}"#);
    write("src/pages/index/index.html", r#"<div id="root"></div>"#);
    write(
        "src/pages/index/Page.tsx",
        "export default function Page() { return null; }",
    );
    write("node_modules/stale.js", "should-not-copy");
    write("dist/old.html", "should-not-copy");
    write(".git/HEAD", "should-not-copy");
}

/// 测试配置：workspace 指向种子根，脚手架与 npm 全部注入 fixture（无真实依赖）
fn proto_cfg(ws_root: PathBuf, scaffold: &Path, npm: &Path) -> Arc<AppConfig> {
    let mut cfg = (*test_cfg(ws_root)).clone();
    cfg.prototype = PrototypeSection {
        scaffold_root: scaffold.display().to_string(),
        npm_path: npm.display().to_string(),
        build_timeout_secs: 30,
    };
    Arc::new(cfg)
}

/// LISTEN fde_events：事件只走 PG NOTIFY（无落库真源），失败通道只能靠监听断言
async fn listen_events(db: &sea_orm::DatabaseConnection) -> sqlx::postgres::PgListener {
    let pool = db.get_postgres_connection_pool().clone();
    let mut listener = sqlx::postgres::PgListener::connect_with(&pool)
        .await
        .expect("LISTEN 连接");
    listener.listen("fde_events").await.expect("LISTEN 注册");
    listener
}

/// 等到指定项目与类型的事件（其余事件跳过），3s 超时判失败
async fn wait_event(
    listener: &mut sqlx::postgres::PgListener,
    project_id: i64,
    kind: &str,
) -> serde_json::Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let note = tokio::time::timeout(remaining, listener.recv())
            .await
            .unwrap_or_else(|_| panic!("等待事件 {kind} 超时"))
            .expect("读取通知");
        let ev: serde_json::Value = serde_json::from_str(note.payload()).expect("事件 JSON");
        if ev["projectId"].as_i64() == Some(project_id) && ev["kind"].as_str() == Some(kind) {
            return ev;
        }
    }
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
    let b = crate::shared::baseline_domain::ensure_initial_baseline(db, project_id)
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

/// 分支装配 + 脚手架落位 + 收口构建 + dist 登记：run batch=0、registry 双件、提示词含
/// PRD/索引、排除项不落 workspace、构建产物只搬 dist 子树、job complete
#[tokio::test]
async fn prototype_job_installs_scaffold_builds_dist_and_registers_artifact() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    // workspace 与 seed_all_artifacts fixture 同根（PRD 等产物文件登记自该根目录）
    let project_id = next_id();
    let ws_root = std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}"));
    let baseline_id = seed_project(&db, project_id).await;

    let scaffold = std::env::temp_dir().join(format!("fde-mini-scaffold-{project_id}"));
    make_mini_scaffold(&scaffold);
    let (npm, npm_root) = make_fake_npm(&format!("proto-run-{project_id}"), FAKE_NPM_BUILD_OK);

    let provider = Arc::new(RecordingProvider::new(vec![
        step_write(
            "prototype_work/src/pages/list/index.html",
            r#"<div id="root"></div>"#,
        ),
        step_write(
            "prototype_work/src/pages/list/Page.tsx",
            "export default function Page() { return null; }",
        ),
        step_text("已生成列表页原型，覆盖全部条目"),
    ]));
    let llm = crate::test::common::test_resolver(&db, provider.clone()).await;
    let cfg = proto_cfg(ws_root.clone(), &scaffold, &npm);
    let queue = Arc::new(MockQueue::new());
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg,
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

    // registry 双件：workspace_files + prototype_build（HashMap 无序，按集合比对）
    let mut tools = provider.first_tools();
    tools.sort();
    assert_eq!(
        tools,
        vec!["prototype_build".to_string(), "workspace_files".to_string()],
        "prototype 双件 registry"
    );

    // 系统提示词：PRD 全文（seed_all_artifacts 种子内容"种子内容"）+ 两段索引 + registry 索引
    let prompt = provider.first_system();
    assert!(prompt.contains("种子内容"), "PRD 全文必须拼入系统提示词");
    assert!(prompt.contains("【需求条目索引"), "条目索引段在场");
    assert!(prompt.contains("【其余产物索引"), "产物索引段在场");
    assert!(prompt.contains("prototype_work"), "落笔目录");
    assert!(prompt.contains("registry-index.json"), "脚手架索引注入");
    assert!(prompt.contains("src/pages/<page>/"), "MPA 页面目录约定");
    // 视觉基座纪律（ADR-024：devl+coss 脚手架组装白名单）
    assert!(prompt.contains("最相近的 screen/block 派生"), "白名单派生纪律在场");
    assert!(!prompt.contains("tabler"), "Tabler 表述必须清除");

    let ws = WorkspaceFs::open(&ws_root, project_id);
    // 脚手架落位：内容与 fixture 一致
    assert!(
        ws.exists("prototype_work/package.json").await.expect("探测脚手架"),
        "脚手架 package.json 应落位"
    );
    assert!(
        ws.exists("prototype_work/registry-index.json")
            .await
            .expect("探测索引"),
        "组件索引应随脚手架落位"
    );
    assert!(
        ws.exists("prototype_work/src/pages/index/index.html")
            .await
            .expect("探测示例页"),
        "预置示例页应落位"
    );
    // 排除项（node_modules 里 fake npm ci 新建的目录内容不在拷贝清单内）
    for excluded in ["node_modules/stale.js", "dist/old.html", ".git/HEAD"] {
        assert!(
            !ws.exists(&format!("prototype_work/{excluded}"))
                .await
                .expect("探测排除项"),
            "排除项不应落位: {excluded}"
        );
    }

    // 收口构建：dist 产物搬运登记（入口 index.html 可预览）
    assert!(
        ws.exists("artifacts/prototype/baseline1/index.html")
            .await
            .expect("探测搬运目标"),
        "dist/index.html 已搬运到 artifacts/prototype/baseline1/"
    );
    let entry = ws
        .read("artifacts/prototype/baseline1/index.html")
        .await
        .expect("读产物入口");
    assert_eq!(entry, b"<html>built</html>".to_vec(), "搬运的是构建产物");
    assert!(
        !ws.exists("prototype_work/dist/index.html")
            .await
            .expect("探测源残留"),
        "dist 产物已整体搬运（空目录残留无害）"
    );
    // 登记口径收窄到 dist：TSX 源码留 workspace，不进产物目录
    assert!(
        ws.exists("prototype_work/src/pages/list/Page.tsx")
            .await
            .expect("探测源码"),
        "模型落笔的源码留 workspace 供对话迭代"
    );
    assert!(
        !ws.exists("artifacts/prototype/baseline1/src/pages/list/Page.tsx")
            .await
            .expect("探测源码越界"),
        "dist 之外的源码不得进产物目录"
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
        "relative_path 指向 dist 产物入口：{}",
        artifact.relative_path
    );

    cleanup_dir(&ws_root);
    cleanup_dir(&scaffold);
    cleanup_dir(&npm_root);
}

/// 收口构建失败：构建不通过绝不登记 → run failed + EV_RUN_FAILED + job fail
#[tokio::test]
async fn prototype_job_build_failure_fails_run_and_emits_event() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let ws_root = std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}"));
    let baseline_id = seed_project(&db, project_id).await;

    let scaffold = std::env::temp_dir().join(format!("fde-mini-scaffold-fail-{project_id}"));
    make_mini_scaffold(&scaffold);
    let (npm, npm_root) = make_fake_npm(&format!("proto-fail-{project_id}"), FAKE_NPM_BUILD_FAIL);

    // 监听须在 run 之前建立：NOTIFY 不重放
    let mut listener = listen_events(&db).await;

    // 模型自称已完成（构建是否通过由 worker 兜底判定，不信模型自述）
    let provider = Arc::new(RecordingProvider::new(vec![step_text("已生成全部页面")]));
    let llm = crate::test::common::test_resolver(&db, provider.clone()).await;
    let cfg = proto_cfg(ws_root.clone(), &scaffold, &npm);
    let queue = Arc::new(MockQueue::new());
    let deps = WorkerDeps {
        db: db.clone(),
        queue: queue.clone(),
        cfg,
        llm,
    };
    let job = proto_job(project_id, baseline_id, None);

    run_one(&deps, job.clone()).await.expect("run_one 应成功");

    // run 收口为 failed，摘要带构建报错尾部（模型/用户可诊断）
    let run = RunEntity::find()
        .filter(RunColumn::ProjectId.eq(project_id))
        .filter(RunColumn::Batch.eq(0i32))
        .one(&*db)
        .await
        .expect("查 run")
        .expect("run 行存在");
    assert_eq!(run.status, "failed", "构建不过 = run failed");
    let summary = run.summary.unwrap_or_default();
    assert!(
        summary.contains("收口构建失败"),
        "摘要应说明收口构建失败: {summary}"
    );
    assert!(summary.contains("TS2304"), "摘要应带报错尾部: {summary}");

    // job fail（不可恢复态）
    assert!(queue.completed().is_empty(), "构建失败不得 complete job");
    assert!(
        queue
            .failed()
            .iter()
            .any(|(id, r)| *id == job.id && r.contains("收口构建失败")),
        "job 应 fail 并带失败原因"
    );

    // 失败事件送达（前端既有失败提示链路复用）
    let ev = wait_event(&mut listener, project_id, EV_RUN_FAILED).await;
    assert_eq!(ev["payload"]["batch"], 0, "原型事件固定 batch=0");
    assert!(
        ev["payload"]["error"]
            .as_str()
            .unwrap_or_default()
            .contains("收口构建失败"),
        "事件 error 应说明构建失败: {ev}"
    );

    // 未登记（dist 未产出）
    let rows = ArtifactEntity::find()
        .filter(ArtifactColumn::ProjectId.eq(project_id))
        .filter(ArtifactColumn::ArtifactType.eq(ArtifactType::Prototype))
        .all(&*db)
        .await
        .expect("查登记行");
    assert!(rows.is_empty(), "构建失败不得登记原型");
    let ws = WorkspaceFs::open(&ws_root, project_id);
    assert!(
        !ws.exists("artifacts/prototype/baseline1/index.html")
            .await
            .expect("探测产物目录"),
        "构建失败不得搬运产物目录"
    );

    cleanup_dir(&ws_root);
    cleanup_dir(&scaffold);
    cleanup_dir(&npm_root);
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

    let scaffold = std::env::temp_dir().join(format!("fde-mini-scaffold-budget-{project_id}"));
    make_mini_scaffold(&scaffold);
    let (npm, npm_root) = make_fake_npm(&format!("proto-budget-{project_id}"), FAKE_NPM_BUILD_OK);

    // 每轮都调工具（预算打满）
    let provider = Arc::new(RecordingProvider::new(
        (0..5).map(|_| step_tool_loop()).collect(),
    ));
    let llm = crate::test::common::test_resolver(&db, provider.clone()).await;
    let mut cfg = (*proto_cfg(ws_root.clone(), &scaffold, &npm)).clone();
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

    cleanup_dir(&ws_root);
    cleanup_dir(&scaffold);
    cleanup_dir(&npm_root);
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

    cleanup_dir(&ws_root);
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

    let scaffold = std::env::temp_dir().join(format!("fde-mini-scaffold-msg-{project_id}"));
    make_mini_scaffold(&scaffold);
    let (npm, npm_root) = make_fake_npm(&format!("proto-msg-{project_id}"), FAKE_NPM_BUILD_OK);

    let provider = Arc::new(RecordingProvider::new(vec![
        step_write("prototype_work/src/pages/index/Page.tsx", "export default () => null;"),
        step_text("完成"),
    ]));
    let llm = crate::test::common::test_resolver(&db, provider.clone()).await;
    let cfg = proto_cfg(ws_root.clone(), &scaffold, &npm);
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

    cleanup_dir(&ws_root);
    cleanup_dir(&scaffold);
    cleanup_dir(&npm_root);
}
