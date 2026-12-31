//! 测试公共 fixture：测试库连接 + MockProvider + MockQueue + 假 npm 脚本

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use sea_orm::{ConnectionTrait, Database, DatabaseConnection};
use serde_json::json;

use crate::agent::provider::{LlmProvider, StreamEvent};
use crate::migration::Migrator;
use crate::shared::models::agent_run_job::{ActiveModel, JobKind, JobStatus, Model as JobModel};
use crate::shared::models::base::now_millis;
use crate::shared::queue::{JobQueue, NewJob};
use sea_orm_migration::MigratorTrait;

/// DB 测试全局串行锁：DB 用例共享一个活体库（队列 claim 是全局 FIFO、固定测试 id），
/// 串行执行 + 每次进场的 TRUNCATE 清场，消除并行互抢与跨运行残留。
static DB_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// 持有串行锁的测试库句柄（Deref 到 DatabaseConnection；drop 时释放锁）
pub struct TestDb {
    db: DatabaseConnection,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

impl std::ops::Deref for TestDb {
    type Target = DatabaseConnection;
    fn deref(&self) -> &DatabaseConnection {
        &self.db
    }
}

/// 连接测试库并执行迁移；未设置 FDE_TEST_DATABASE_URL 或连接失败时返回 None（测试自行跳过）
pub async fn connect_test_db() -> Option<TestDb> {
    let Ok(url) = std::env::var("FDE_TEST_DATABASE_URL") else {
        eprintln!("跳过 DB 测试：未设置 FDE_TEST_DATABASE_URL");
        return None;
    };
    let db = match Database::connect(&crate::shared::config::pg_url_without_stmt_cache(&url)).await
    {
        Ok(db) => db,
        Err(e) => {
            eprintln!("跳过 DB 测试：连接失败 {e}");
            return None;
        }
    };
    if let Err(e) = Migrator::up(&db, None).await {
        eprintln!("跳过 DB 测试：迁移失败 {e}");
        return None;
    }

    // 串行进场 + 清场（业务表全部清空，排除并行互抢与上次运行残留）
    let guard = DB_LOCK.lock().await;
    let cleanup = "TRUNCATE projects, requirements, clarifications, requirement_sources, \
        baselines, baseline_items, artifacts, chat_messages, agent_runs, agent_run_jobs, \
        llm_providers, llm_models, questionnaire_rounds, questionnaire_items, \
        completeness_audits, gap_items, meeting_fragments, recording_chunks, \
        interview_question_cards;";
    if let Err(e) = db.execute_unprepared(cleanup).await {
        eprintln!("警告：测试清场失败 {e}");
    }

    Some(TestDb { db, _guard: guard })
}

/// Mock LLM Provider：按调用次序回放预置事件流
pub struct MockProvider {
    steps: Mutex<Vec<Vec<StreamEvent>>>,
    calls: AtomicUsize,
}

impl MockProvider {
    /// 预置步骤流
    pub fn new(steps: Vec<Vec<StreamEvent>>) -> Self {
        Self {
            steps: Mutex::new(steps),
            calls: AtomicUsize::new(0),
        }
    }

    /// 已调用次数
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

/// 纯文本收口步骤
pub fn step_text(text: &str) -> Vec<StreamEvent> {
    vec![
        StreamEvent::TextDelta(text.to_string()),
        StreamEvent::End {
            stop_reason: "end_turn".to_string(),
            prompt_tokens: 10,
            completion_tokens: 10,
        },
    ]
}

/// ask_user 挂起步骤
pub fn step_ask_user() -> Vec<StreamEvent> {
    vec![
        StreamEvent::ToolUse(crate::shared::schema::chat::ToolCall {
            id: "call-1".to_string(),
            name: "ask_user".to_string(),
            args: json!({
                "questions": [
                    {"text": "系统的主要用户是谁？", "options": ["内部员工", "外部客户"]}
                ]
            }),
        }),
        StreamEvent::End {
            stop_reason: "tool_use".to_string(),
            prompt_tokens: 10,
            completion_tokens: 10,
        },
    ]
}

#[async_trait::async_trait]
impl LlmProvider for MockProvider {
    async fn chat_stream(
        &self,
        _history: &crate::shared::schema::chat::ConversationHistory,
        _tools: &[crate::agent::tools::ToolSpec],
    ) -> anyhow::Result<std::pin::Pin<Box<dyn futures::Stream<Item = StreamEvent> + Send>>> {
        let idx = self.calls.fetch_add(1, Ordering::SeqCst);
        let step = self
            .steps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(idx)
            .cloned()
            .unwrap_or_else(|| step_text("(mock 无更多步骤)"));
        Ok(Box::pin(futures::stream::iter(step)))
    }
}

/// 内存 JobQueue：无 PG 场景断言入队/收口
pub struct MockQueue {
    jobs: Mutex<Vec<JobModel>>,
    seq: AtomicI64,
    completed: Mutex<Vec<i64>>,
    failed: Mutex<Vec<(i64, String)>>,
}

impl MockQueue {
    /// 空队列
    pub fn new() -> Self {
        Self {
            jobs: Mutex::new(Vec::new()),
            seq: AtomicI64::new(1),
            completed: Mutex::new(Vec::new()),
            failed: Mutex::new(Vec::new()),
        }
    }

    /// 已完成 job id
    pub fn completed(&self) -> Vec<i64> {
        self.completed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 已失败 job (id, reason)
    pub fn failed(&self) -> Vec<(i64, String)> {
        self.failed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 全部 job 快照 (id, kind 字符串, payload)——入队断言用
    pub fn claim_all_for_test(&self) -> Vec<(i64, String, serde_json::Value)> {
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|j| {
                (
                    j.id,
                    j.kind.as_str().to_string(),
                    j.payload.clone().unwrap_or(serde_json::Value::Null),
                )
            })
            .collect()
    }
}

impl Default for MockQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl JobQueue for MockQueue {
    async fn enqueue(&self, job: NewJob) -> anyhow::Result<JobModel> {
        let id = self.seq.fetch_add(1, Ordering::SeqCst);
        let now = now_millis();
        let model = JobModel {
            id,
            project_id: job.project_id,
            kind: job.kind,
            payload: job.payload,
            status: JobStatus::Pending,
            claimed_at: None,
            created_at: now,
            updated_at: now,
        };
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(model.clone());
        Ok(model)
    }

    async fn claim(&self) -> anyhow::Result<Option<JobModel>> {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = jobs.iter_mut().find(|j| j.status == JobStatus::Pending) {
            job.status = JobStatus::Claimed;
            job.claimed_at = Some(now_millis());
            return Ok(Some(job.clone()));
        }
        Ok(None)
    }

    async fn complete(&self, job_id: i64, _claimed_at: Option<i64>) -> anyhow::Result<()> {
        self.completed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(job_id);
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = jobs.iter_mut().find(|j| j.id == job_id) {
            job.status = JobStatus::Completed;
        }
        Ok(())
    }

    async fn fail(
        &self,
        job_id: i64,
        _claimed_at: Option<i64>,
        reason: &str,
    ) -> anyhow::Result<()> {
        self.failed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((job_id, reason.to_string()));
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = jobs.iter_mut().find(|j| j.id == job_id) {
            job.status = JobStatus::Failed;
        }
        Ok(())
    }

    async fn reclaim_stale(&self, older_than_ms: i64) -> anyhow::Result<u64> {
        let cutoff = now_millis() - older_than_ms;
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let mut count = 0u64;
        for job in jobs.iter_mut() {
            if job.status == JobStatus::Claimed && job.claimed_at.is_some_and(|t| t < cutoff) {
                job.status = JobStatus::Pending;
                job.claimed_at = None;
                count += 1;
            }
        }
        Ok(count)
    }
}

/// 构造 Start job 实体（DB 测试直接插库用）
pub fn start_job_active(project_id: i64, content: &str, batch: i32) -> ActiveModel {
    let now = now_millis();
    ActiveModel {
        id: sea_orm::Set(crate::shared::models::base::next_id()),
        project_id: sea_orm::Set(project_id),
        kind: sea_orm::Set(JobKind::Start),
        payload: sea_orm::Set(Some(json!({"content": content, "batch": batch}))),
        status: sea_orm::Set(JobStatus::Pending),
        claimed_at: sea_orm::Set(None),
        created_at: sea_orm::Set(now),
        updated_at: sea_orm::Set(now),
    }
}

/// 为当前活跃 open 基线登记齐全部 5 类产物（守卫用例 / 既有 seal 用例的产物种子）。
/// 独立临时 workspace，源文件随写随登记，路径互不干扰；走 register_artifact 真实
/// 入口而非裸插行——种子路径与生产路径一致，登记逻辑变更时 fixture 自动跟随。
/// prototype 不在种子口径（sealed 后派生产物，ADR-021，守卫恒 5 类）
pub async fn seed_all_artifacts(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
) -> Vec<crate::shared::models::artifact::Model> {
    use sea_orm::strum::IntoEnumIterator;

    use crate::shared::artifact_domain::{self, RegisterInput};
    use crate::shared::models::artifact::ArtifactType;
    use crate::shared::workspace_fs::WorkspaceFs;

    let root = std::env::temp_dir().join(format!("fde-seed-artifacts-{project_id}"));
    let ws = WorkspaceFs::open(&root, project_id);
    let mut rows = Vec::new();
    for t in ArtifactType::iter().filter(|t| !matches!(t, ArtifactType::Prototype)) {
        let path = format!("docs/{}.md", t.as_str());
        ws.write(&path, format!("# {}\n种子内容", t.as_label()).as_bytes())
            .await
            .expect("写产物源文件");
        let (m, _) = artifact_domain::register_artifact(
            db,
            &ws,
            project_id,
            RegisterInput {
                source_rel_path: path,
                artifact_type: t,
            },
        )
        .await
        .expect("登记产物");
        rows.push(m);
    }
    rows
}

/// 种一条全 closed 的 active 审计记录（009 定稿门禁：直接调 seal_baseline /
/// 提交定稿卷的既有用例需满足审计门禁）。绕开 record_audit 真实入口——
/// 其证据校验要求 evidenceIds 均为该基线真实条目，空基线场景无法经真实入口
/// 产出 AllClosed；fixture 直插行精确表达"全闭合无缺口"的 gate 语义。
/// 证据 id 取该基线未删条目（如有），保持 dimensions JSON 与真实落库形态一致。
pub async fn seed_all_closed_audit(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    baseline_id: i64,
) -> i64 {
    use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};

    use crate::shared::models::completeness_audit::ActiveModel as AuditActive;
    use crate::shared::models::requirement::{Column as ReqColumn, Entity as ReqEntity};

    let evidence_ids: Vec<i64> = ReqEntity::find()
        .filter(ReqColumn::ProjectId.eq(project_id))
        .filter(ReqColumn::BaselineId.eq(baseline_id))
        .filter(ReqColumn::DeletedAt.is_null())
        .all(db)
        .await
        .expect("查基线条目")
        .iter()
        .map(|r| r.id)
        .collect();
    let dims: Vec<serde_json::Value> = crate::shared::audit_domain::AUDIT_DIMENSIONS
        .iter()
        .map(|(k, _, _)| {
            json!({"key": k, "status": "closed", "evidenceIds": evidence_ids, "gaps": []})
        })
        .collect();
    AuditActive {
        id: Set(crate::shared::models::base::next_id()),
        project_id: Set(project_id),
        baseline_id: Set(Some(baseline_id)),
        run_id: Set(crate::shared::models::base::next_id()),
        batch: Set(1),
        turn: Set(1),
        dimensions: Set(json!(dims)),
        closed_count: Set(7),
        summary: Set(Some("全闭合种子审计".to_string())),
        status: Set(crate::shared::models::completeness_audit::STATUS_ACTIVE.to_string()),
        created_at: Set(now_millis()),
    }
    .insert(db)
    .await
    .expect("种全闭合审计")
    .id
}

/// 写假 npm 脚本并赋可执行权限，返回（脚本路径，脚本所在目录＝可作 cwd）
/// npm 构建链路测试（prototype_support / prototype_build 工具）通用 fixture
pub fn make_fake_npm(tag: &str, body: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("fde-fake-npm-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("创建临时目录");
    let script = root.join("npm");
    std::fs::write(&script, body).expect("写假 npm 脚本");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("赋可执行权限");
    }
    (script, root)
}

/// 测试构建配置（指向假 npm 脚本）
pub fn npm_cfg(npm_path: &str, timeout_secs: u64) -> crate::agent::prototype_support::PrototypeBuildCfg {
    crate::agent::prototype_support::PrototypeBuildCfg {
        npm_path: npm_path.to_string(),
        build_timeout_secs: timeout_secs,
    }
}

/// 递归清理假 npm 临时目录（失败静默，防测试尾部报错干扰结果判定）
pub fn cleanup_dir(root: &std::path::Path) {
    std::fs::remove_dir_all(root).ok();
}

/// 构造测试 AppConfig（不读 env，workspace_root 指向临时目录；LLM 默认 mock/mock）
pub fn test_cfg(workspace_root: std::path::PathBuf) -> Arc<crate::shared::config::AppConfig> {
    use crate::shared::config::{AppConfig, LlmConfig, LlmModelConfig, LlmProviderConfig};
    Arc::new(AppConfig {
        database_url: String::new(),
        workspace_root,
        gateway_bind: "127.0.0.1:0".to_string(),
        worker_concurrency: 2,
        poll_interval_ms: 50,
        log_level: "warn".to_string(),
        snowflake: (0, 1),
        agent_max_turns: 24,
        agent_interview_max_turns: 6,
        agent_max_cost_cny: 5.0,
        gateway_api_token: None,
        prototype: Default::default(),
        llm: LlmConfig {
            default_provider: Some("mock".to_string()),
            translator_model: None,
            summarizer_model: None,
            default_model: Some("mock".to_string()),
            providers: vec![LlmProviderConfig {
                name: "mock".to_string(),
                adapter: "mock".to_string(),
                base_url: "http://localhost".to_string(),
                api_key: Some("test-key".to_string()),
                api_key_env: None,
            }],
            models: vec![LlmModelConfig {
                name: "mock".to_string(),
                provider: "mock".to_string(),
                default: true,
            }],
        },
    })
}

/// 测试用 LlmResolver：绑定测试库并种入 mock/mock 行，默认解析命中注入的 MockProvider
pub async fn test_resolver(
    db: &sea_orm::DatabaseConnection,
    mock: Arc<dyn crate::agent::provider::LlmProvider>,
) -> Arc<crate::agent::provider::LlmResolver> {
    use crate::shared::models::{base::next_id, base::now_millis, llm_model, llm_provider};
    use sea_orm::{ActiveModelTrait, Set};

    // 种入 mock provider/model 行（默认解析用；构建被 override 短路，不会真实调网络）
    let now = now_millis();
    let pid = llm_provider::ActiveModel {
        id: Set(next_id()),
        name: Set("mock".to_string()),
        adapter: Set("mock".to_string()),
        base_url: Set("http://localhost".to_string()),
        api_key: Set(Some("test-key".to_string())),
        api_key_env: Set(None),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("种 mock provider");
    llm_model::ActiveModel {
        id: Set(next_id()),
        name: Set("mock".to_string()),
        provider_id: Set(pid.id),
        is_default: Set(true),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("种 mock model");

    Arc::new(crate::agent::provider::LlmResolver::new(db).with_override("mock", "mock", mock))
}
