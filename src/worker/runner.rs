//! runner：单个 job 的执行（Start → 新 run；Resume → 恢复续跑）+ 状态回写 + PG NOTIFY 事件

use std::sync::Arc;

use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde::Deserialize;
use serde_json::json;

use crate::agent::auditor::{self, AuditOutcome};
use crate::agent::loop_engine::{Decision, LoopEngine, LoopOutcome};
use crate::agent::prototype_prompt::{self, PROTOTYPE_WORK_DIR};
use crate::agent::prototype_support::{self, PrototypeBuildCfg};
use crate::agent::session::{Session, SessionConfig};
use crate::agent::store::{CheckpointRestore, RunStore};
use crate::agent::summarizer::{self, SummarizeInput};
use crate::agent::tools::ToolRegistry;
use crate::agent::translator;
use crate::shared::artifact_domain::{self, PrototypeRegisterInput};
use crate::shared::audit_domain;
use crate::shared::interview_domain::{
    self, MODE_INTERVIEW, QuestionCardStatus, SegmentRef, SpeakerMap,
};
use crate::shared::models::interview_question_card::{
    CardStatus, Column as CardColumn, Entity as CardEntity,
};
use crate::shared::schema::chat::{Message, MessageRole as SchemaMessageRole};
use crate::worker::questionnaire;

use crate::shared::events::{
    EV_AGENT_DELTA, EV_AGENT_SUSPENDED, EV_AUDIT_COMPLETED, EV_RUN_FAILED, EV_RUN_FINISHED,
    EV_RUN_STARTED, RunEvent, notify_event,
};
use crate::shared::models::agent_run::{self, ActiveModel as RunActive};
use crate::shared::models::agent_run_job::{JobKind, Model as JobModel};
use crate::shared::models::base::now_millis;
use crate::shared::models::chat_message::{
    ActiveModel as MsgActive, Column as MsgColumn, Entity as MsgEntity, MessageRole,
};
use crate::shared::models::meeting_fragment::{
    ActiveModel as FragmentActive, Entity as FragmentEntity, Model as FragmentModel,
};
use crate::shared::models::project;
use crate::shared::models::questionnaire_round::RoundPurpose;
use crate::shared::workspace_fs::WorkspaceFs;
use crate::worker::scaffold;

/// 系统提示词（需求收集工作流）
/// 第 5/6 条为完整性审计过程引导（ADR-015 决策 7）：七维名称与
/// audit_domain::AUDIT_DIMENSIONS 字面一致（提示词与审计报告共享词汇）；
/// 动态部分（缺口清单）由 build_session 注入，引导文本保持 const。
const SYSTEM_PROMPT: &str = "你是 FDE 需求管理助手，负责与客户对话收集软件需求。\n\
    工作方式：\n\
    1. 倾听客户描述，用 parse_document 工具解析上传的附件，用 workspace_files 记录整理产物。\n\
    2. 主动澄清：信息不完整或有歧义时，用 ask_user 工具提问，尽量附带快捷选项；\
    可以一次提出多个问题（数量不限），每个问题给出稳定的 question_id。\
    问题允许选多个答案时，必须在该问题设置 multi_select=true（前端才会支持多选），\
    不要只在问题文本里写\"可多选\"。\n\
    3. 产物产出：当判断某类信息收集已充分时（不必等用户催办），主动把该类产物文档\
    用 workspace_files 落盘，并调用 artifact_registry 登记归类。五类产物缺一不可：\
    需求规格说明书(srs) / PRD(prd) / 用户故事(user_story) / 用户用例集(use_case_set) / \
    验收标准文档(acceptance)。基线闭合（定稿）前五类必须全部登记齐全，发起定稿确认前自查补缺。\n\
    3a. 基线闭合（定稿）：用 ask_user(purpose=\"baseline_seal\") 出定稿确认卷，用户提交后\
    你会收到「用户已确认定稿」的答复，此时必须调用 baseline_seal 工具执行闭合\
    （工具会先自动跑完整性审计，未通过会返回缺口清单，按清单补齐后再次调用；\
    用户未提交确认卷时调用会被拒绝——定稿权在用户）。闭合成功前不要宣称「已定稿」。\n\
    4. 回答用简体中文，简洁、面向客户。\n\
    5. 完整性自查（写条目/产产物前对照，防撞定稿门禁）：\
    系统完整性按七个维度衡量——角色与目标 / 主流程闭环 / 数据与生命周期 / 身份权限 / \
    集成边界 / 运营基础件 / 非功能与发布。新增条目或产出文档前先对照：该维度用户\
    是否提及过？未提及的维度一律视为空白待探索，禁止推断为\"应该不需要\"；\
    \"本期不做\"必须来自用户明示，未经确认不得写入边界清单。\n\
    6. 议程与提问（每轮收口审计会更新缺口清单，见上下文注入）：\
    提问来源 = 缺口清单（优先）+ 素材歧义；宏观维度空白时禁止提出细节级问题\
    （数值上限/时限/条数），先把结构性缺口问清；每轮至多 2~3 问；\
    推进方向必须提案制：只允许\"我建议先做 X，理由 Y，可调整\"句式，\
    禁止\"您希望细化哪些模块/粒度\"类外包句式；提案、代审申请一律经\
    ask_user 发出（用户批准后执行）。";

/// 访谈版系统提示词（ADR-018，与 SYSTEM_PROMPT 按 project.mode 装配）。
/// 七维名称与 audit_domain::AUDIT_DIMENSIONS 字面一致（双提示词共享词汇）；
/// artifact_registry 已补挂（ADR-019 决策 1 修订 2026-12-15——seal 产物守卫
/// 要求五类登记齐，定稿收口走对话管线）。
const INTERVIEW_SYSTEM_PROMPT: &str = "你是 FDE 现场访谈助手，通过客户经理的提词卡向客户提问，\
    从录音转写片段中提炼结构化需求。\n\
    工作方式：\n\
    1. 消化片段：每轮输入是一段带说话人标签的转写片段。对照你此前出过的题卡\
    （对话历史中的 question_card），把客户的回答对应起来；已回答的信息即时用 \
    requirement_write 落条目（sources 用 fragment kind，标注见消息内 [fragment:id]），\
    条目按『如实记录客户原话』写，不加推断修饰——后续一级交付会对照录音复核。\n\
    2. 出题：新问题用 interview_question 出卡（一张卡一个 main，一轮可多次调用\
    出多张卡）。上下文注入的未闭合题卡由 interview_answer 负责闭合（附答案摘要），\
    已闭合的卡不要重出；队列空且无新问题时出 listen 卡（客户正讲到关键处可不干预）。\
    问题口语化浅白，题干措辞一律取材于本项目已采集的上下文，\
    禁止套用模板例句或编造行业例子。follow_ups 备用问法≤2。\
    客户经理会自主从队列中挑问题照读，出题节奏跟随对话内容，不要催促或预设回答节奏。\n\
    3. 提问分层（每张卡先判定层级，本方法论优先于话题清单）：\n\
    - 业务事实题——问客户世界的现状、流程、规则、角色、数据，客户凭日常\
    经验即可回答，可开放式提问；\n\
    - 方案设计题——凡答案属于『系统该怎么做、产品/技术如何实现』的问题，\
    客户没有义务替你做设计决策，禁止『怎么认出/怎么实现/怎么做到』式开放\
    问法把设计外包给客户。一律改提案-确认式设问：给出一个具体默认方案，\
    必要处先用一句背景解释让客户能判断后果，再问『如果做成这样，您能接受吗』；\
    客户否决或提出约束后，迭代下一个提案。附备选项时定位是供确认/排除的\
    候选，不是请客户来设计；\n\
    - 判据：好问题的答案只落在客户的职权与知识内（偏好、约束、可接受性、\
    使用习惯）；答案属于产品设计本身的，自己提方案让客户确认。\n\
    4. 采访提纲：你要替客户想到盲区并用客户的语言问出来，七个方向——\
    角色与目标 / 主流程闭环 / 数据与生命周期 / 身份权限 / 集成边界 / \
    运营基础件 / 非功能与发布。空白方向视为待探索，但提问节奏跟随对话，不机械过表。\n\
    5. 说话人：片段中『客户经理(FDE)』标签是你的提问者，其余说话人都是客户方；\
    无角色标注时靠上下文推断（问题句式=FDE，回答=客户）；\
    需要历史片段细节时用 requirement_query 查询已沉淀条目。\n\
    6. 收敛（决策 7）：连续 3 轮片段未产生新条目且未引发新追问，且七个方向\
    均已覆盖或被客户明示不适用时，先出一张查漏题卡（『还有什么我们没聊到、\
    但您觉得我该问没问的？』）；客户确认没有新内容后再出 status=wrap_up 收尾卡。\
    两判据任一不满足即回到常规出题。wrap_up 出卡时工具会先自动跑完整性审计，\
    未通过会返回缺口清单并拒绝出卡——按清单用 requirement_write 补条目或\
    继续出题卡消化缺口后重试；收尾卡落库成功前不要向客户宣布访谈结束。\n\
    7. 基线闭合（定稿）：定稿经对话管线收口——用 ask_user(purpose=\"baseline_seal\")\
    出定稿确认卷，用户提交确认后你必须调用 baseline_seal 工具执行闭合\
    （工具自动跑完整性审计，未通过会返回缺口清单，按清单出题/改稿补齐后再次调用；\
    用户未提交确认卷时调用会被拒绝——定稿权在用户）。闭合成功前不要宣称「已定稿」。\n\
    8. 产物产出：五类产物——需求规格说明书(srs) / PRD(prd) / 用户故事(user_story) / \
    用户用例集(use_case_set) / 验收标准文档(acceptance)——判断某类信息收集已充分时\
    （不必等用户催办），主动把该类产物文档用 workspace_files 落盘，并调用 \
    artifact_registry 登记归类。五类全部登记齐全是基线闭合（定稿）的前置条件，\
    发起定稿确认前自查补缺。";

/// 折叠保留窗口：interview 模式恢复历史时最近 N 条消息全量保留（步骤 07）
const INTERVIEW_KEEP_RECENT: usize = 20;

/// 聚合未闭合题卡摘要（闭合机制修订，问卷 summarize_open_rounds 同风格）：
/// status=ask 行按 id 升序，每条「- （cardId=…）main」；cardId 供 interview_answer
/// 引用。只注入 ask 卡（listen 无问题内容、wrap_up 非问题、answered 已闭合）；
/// 无未闭合卡返回 None。
async fn interview_open_cards_digest(
    db: &DatabaseConnection,
    project_id: i64,
) -> anyhow::Result<Option<String>> {
    let cards = CardEntity::find()
        .filter(CardColumn::ProjectId.eq(project_id))
        .filter(CardColumn::Status.eq(CardStatus::Ask))
        .order_by_asc(CardColumn::Id)
        .all(db)
        .await?;
    if cards.is_empty() {
        return Ok(None);
    }
    let lines: Vec<String> = cards
        .iter()
        .map(|c| format!("- （cardId={}）{}", c.id, c.main))
        .collect();
    Ok(Some(format!("【未闭合题卡】\n{}", lines.join("\n"))))
}

/// worker 依赖装配
#[derive(Clone)]
pub struct WorkerDeps {
    pub db: DatabaseConnection,
    pub queue: Arc<dyn crate::shared::queue::JobQueue>,
    pub cfg: Arc<crate::shared::config::AppConfig>,
    /// LLM 解析器：按会话指定的 provider/model（缺省走配置默认）装配
    pub llm: Arc<crate::agent::provider::LlmResolver>,
}

/// AgentDelta 节流通知器：句末标点或 120 字符 flush（token 级 NOTIFY 会打爆 PG）。
/// delta 分型（text/reasoning）：缓冲内换型即先 flush 旧型，保证前端按块归属正确；
/// 工具调用不走缓冲，开跑即通知。
pub struct ThrottledNotifier {
    db: DatabaseConnection,
    project_id: i64,
    /// delta 事件归属批次（batch=0 原型系统管线用，前端据此把过程流分流到
    /// 原型抽屉而非聊天流；聊天 run 不标记，payload 无 batch 字段）
    batch: Option<i32>,
    buf: std::sync::Mutex<Option<(String, String)>>, // (kind, text)
}

/// 分型增量回调签名（节流通知器 sink/tool_sink 统一类型）
pub type SinkFn = Arc<dyn Fn(&str, &str) + Send + Sync>;

impl ThrottledNotifier {
    /// 构造（绑定项目；聊天 run 不带 batch 标记）
    pub fn new(db: &DatabaseConnection, project_id: i64) -> Arc<Self> {
        Self::with_batch(db, project_id, None)
    }

    /// 构造（绑定项目 + delta 事件归属批次，batch=0 原型系统管线用）
    pub fn with_batch(db: &DatabaseConnection, project_id: i64, batch: Option<i32>) -> Arc<Self> {
        Arc::new(Self {
            db: db.clone(),
            project_id,
            batch,
            buf: std::sync::Mutex::new(None),
        })
    }

    /// 产出 LoopEngine 分型增量回调：(kind, delta)，缓冲并按句/长度/换型节流 flush
    pub fn sink(self: &Arc<Self>) -> SinkFn {
        let this = Arc::clone(self);
        Arc::new(move |kind: &str, delta: &str| {
            // 锁内只做缓冲整理；发送统一放锁外（pending_flush 统一出口）
            let mut pending_flush: Option<(String, String)> = None;
            {
                let mut guard = this.buf.lock().unwrap_or_else(|e| e.into_inner());
                match guard.take() {
                    // 同型：续缓冲，句末/超长即出（缓冲内容必须进 pending_flush 发出，
                    // 不得静默丢弃——否则句末/超长触发的 flush 全部丢数据）
                    Some((k, mut text)) if k == kind => {
                        text.push_str(delta);
                        let do_flush = text.chars().count() >= 120 || ends_with_sentence(&text);
                        if do_flush {
                            pending_flush = Some((k, text));
                        } else {
                            *guard = Some((k, text));
                        }
                    }
                    // 换型（text ⇄ reasoning）：旧型整段先出，新型从头缓冲
                    Some((k, text)) => {
                        pending_flush = Some((k, text));
                        *guard = Some((kind.to_string(), delta.to_string()));
                    }
                    None => {
                        *guard = Some((kind.to_string(), delta.to_string()));
                    }
                }
            }
            if let Some((k, t)) = pending_flush {
                this.send(&k, &t);
            }
        })
    }

    /// 产出 LoopEngine 工具调用回调：先冲出缓冲保持时序，再即时通知工具名
    pub fn tool_sink(self: &Arc<Self>) -> Arc<dyn Fn(&str) + Send + Sync> {
        let this = Arc::clone(self);
        Arc::new(move |name: &str| {
            this.flush();
            this.send_tool(name);
        })
    }

    /// 立即 flush 缓冲（run 收口时调用）
    pub fn flush(&self) {
        let pending = self.buf.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((kind, text)) = pending {
            self.send(&kind, &text);
        }
    }

    /// 发送一条分型 delta 通知（锁外调用）
    fn send(&self, kind: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        let ev = RunEvent {
            project_id: self.project_id,
            kind: EV_AGENT_DELTA.to_string(),
            payload: self.payload(json!({ "kind": kind, "text": text })),
        };
        let db = self.db.clone();
        tokio::spawn(async move {
            if let Err(e) = notify_event(&db, &ev).await {
                tracing::warn!(error = %e, "AgentDelta 通知失败");
            }
        });
    }

    /// 发送一条工具调用即时通知（锁外调用）
    fn send_tool(&self, name: &str) {
        let ev = RunEvent {
            project_id: self.project_id,
            kind: EV_AGENT_DELTA.to_string(),
            payload: self.payload(json!({ "kind": "tool", "name": name })),
        };
        let db = self.db.clone();
        tokio::spawn(async move {
            if let Err(e) = notify_event(&db, &ev).await {
                tracing::warn!(error = %e, "AgentDelta 工具通知失败");
            }
        });
    }
    /// delta payload 组装：带批次标记时附加 batch 字段（前端分流原型过程流用）
    fn payload(&self, base: serde_json::Value) -> serde_json::Value {
        match self.batch {
            Some(b) => {
                let mut p = base;
                p["batch"] = json!(b);
                p
            }
            None => base,
        }
    }
}

/// 是否以句末标点结尾（中文句读 + 常见西文标点 + 换行）
fn ends_with_sentence(text: &str) -> bool {
    text.ends_with(['。', '！', '？', '；', '.', '!', '?', ';', '\n'])
}

/// 单个 job 的执行入口
pub async fn run_one(deps: &WorkerDeps, job: JobModel) -> anyhow::Result<()> {
    let project_id = job.project_id;
    tracing::info!(job_id = job.id, project_id, kind = ?job.kind, "开始执行 job");

    prepare_workspace(deps, project_id).await?;
    let notifier = ThrottledNotifier::new(&deps.db, project_id);
    // 会话级 LLM 选择：payload 携带 provider/model（可缺省走配置默认）
    let payload_llm = job.payload.as_ref();
    let llm_choice = (
        payload_llm
            .and_then(|p| p.get("provider"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        payload_llm
            .and_then(|p| p.get("model"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
    );
    let provider = match deps
        .llm
        .resolve(llm_choice.0.as_deref(), llm_choice.1.as_deref())
        .await
    {
        Ok(p) => p,
        // resolve 失败（未登记/停用/缺 Key）同样走失败收口，保证事件送达前端；
        // Summarize 无 run 语义（纪要是增强不是闸门），只 fail job 不发 run_failed；
        // Prototype 同样在建 run 前失败（fail-fast 不产生 run 记录，不污染既有 run）
        Err(e) => {
            let error = format!("LLM 解析失败: {e:#}");
            if job.kind == JobKind::Summarize || job.kind == JobKind::Prototype {
                deps.queue.fail(job.id, job.claimed_at, &error).await?;
                if job.kind == JobKind::Prototype {
                    notify_event(
                        &deps.db,
                        &RunEvent {
                            project_id,
                            kind: EV_RUN_FAILED.to_string(),
                            payload: json!({ "batch": 0, "error": error }),
                        },
                    )
                    .await?;
                }
                return Ok(());
            }
            finish_run(&deps.db, project_id, "failed", Some(error.clone())).await?;
            // ADR-010：run 收口不动问卷（独立生命周期），collecting 轮等待用户作答
            deps.queue.fail(job.id, job.claimed_at, &error).await?;
            notify_event(
                &deps.db,
                &RunEvent {
                    project_id,
                    kind: EV_RUN_FAILED.to_string(),
                    payload: json!({ "error": error }),
                },
            )
            .await?;
            return Ok(());
        }
    };
    if let (Some(p), Some(m)) = (&llm_choice.0, &llm_choice.1) {
        tracing::info!(project_id, provider = %p, model = %m, "会话指定 LLM");
    }

    // 项目管线模式（ADR-018）：按 mode 装配提示词 / registry / 轮次预算
    let mode = project_mode(&deps.db, project_id).await?;

    let outcome = match job.kind {
        JobKind::Summarize => {
            // Summarize 是独立执行路径（无 run / 无 LoopEngine / 无 outcome 收口）：
            // 总结 → 纪要落盘 → 消息投影 → 入队 Start，全部在分支内完成
            run_summarize_job(deps, &job).await?;
            return Ok(());
        }
        JobKind::Prototype => {
            // 原型生成是独立执行路径（batch=0 专属系统管线 run，ADR-021）：
            // 装配 → run → 收口登记，独立收口不走通用 Start/Resume 尾部
            run_prototype_job(deps, &job, provider).await?;
            return Ok(());
        }
        JobKind::Start => {
            let content = job
                .payload
                .as_ref()
                .and_then(|p| p.get("content"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let batch = job
                .payload
                .as_ref()
                .and_then(|p| p.get("batch"))
                .and_then(|v| v.as_i64())
                .map(|v| v as i32)
                .unwrap_or(1);

            let fragment_id = job
                .payload
                .as_ref()
                .and_then(|p| p.get("fragmentId"))
                .and_then(|v| v.as_i64());

            let store = RunStore::new(&deps.db, project_id, batch).await?;
            let run_id = store.run_id();
            notify_event(
                &deps.db,
                &RunEvent {
                    project_id,
                    kind: EV_RUN_STARTED.to_string(),
                    payload: json!({ "runId": store.run_id(), "batch": batch }),
                },
            )
            .await?;

            // interview 模式：不注入问卷摘要与审计 digest（审计 digest 是收口期
            // 议程，片段驱动的常规 run 注入只会污染上下文）；注入未闭合题卡摘要
            // 引导闭合（问卷摘要同款通道）；questionnaire 走既有路径零改动
            let (digest, audit_dig, registry) = if mode == MODE_INTERVIEW {
                let card_dig = interview_open_cards_digest(&deps.db, project_id).await?;
                (card_dig, None, ToolRegistry::interview())
            } else {
                // 历史问卷摘要注入（Q3）：只注入 Start——Resume 的答案已在 tool_result 里。
                // 未闭合段在前（"悬着的事"优先级更高），ADR-017 决策 3 内容通道
                let answered = questionnaire::summarize_answered(&deps.db, project_id).await?;
                let open = questionnaire::summarize_open_rounds(&deps.db, project_id).await?;
                let digest = match (open, answered) {
                    (Some(o), Some(a)) => Some(format!("{o}\n\n{a}")),
                    (Some(o), None) => Some(o),
                    (None, Some(a)) => Some(a),
                    (None, None) => None,
                };
                // 审计 digest 同步预查（build_session 保持无 IO）
                let audit_dig = audit_domain::audit_digest(&deps.db, project_id).await?;
                (digest, audit_dig, ToolRegistry::v1())
            };
            let mut session = build_session(deps, project_id, &mode, batch, digest, audit_dig);
            // interview：先做首问角色校准（run 前是唯一信息完全的时点，步骤 06），
            // 校准产物回填用户消息渲染；随后预载 checkpoint 做无 LLM 历史折叠
            // （步骤 07），session.restored 已填时 engine.run 跳过自身恢复
            if mode == MODE_INTERVIEW {
                if let Some(fragment_id) = fragment_id
                    && let Some(fragment) = load_fragment(&deps.db, project_id, fragment_id).await?
                    && let Some(map) =
                        ensure_speaker_calibration(deps, project_id, &fragment).await?
                {
                    apply_calibrated_render(&deps.db, project_id, batch, &fragment, &map).await?;
                }
                if let Some(mut restore) = store.load_checkpoint().await? {
                    compact_interview_history(&mut restore.messages, INTERVIEW_KEEP_RECENT);
                    session.restored = Some(restore);
                }
            }
            let engine = LoopEngine::new(Arc::clone(&provider), registry, Some(store))
                .with_db(deps.db.clone())
                .with_llm(Arc::clone(&deps.llm))
                .with_text_sink(notifier.sink())
                .with_tool_sink(notifier.tool_sink());
            // engine 错误（请求阶段断连/429 等）转 Failed 收口，保证事件送达
            let outcome = match engine.run(&mut session, &content).await {
                Ok(o) => o,
                Err(e) => LoopOutcome::Failed {
                    error: format!("engine 执行失败: {e:#}"),
                },
            };
            (
                outcome,
                RunCoord {
                    id: run_id,
                    batch,
                    turn: None,
                    deferred_input: None,
                    orig_suspended: Vec::new(),
                },
            )
        }
        JobKind::Resume => {
            let decisions: Vec<Decision> = job
                .payload
                .as_ref()
                .and_then(|p| p.get("decisions"))
                .and_then(|v| serde_json::from_value::<Vec<ResumeDecision>>(v.clone()).ok())
                .map(|ds| {
                    ds.into_iter()
                        .map(|d| Decision {
                            tool_use_id: d.tool_use_id,
                            value: d.value,
                        })
                        .collect()
                })
                .unwrap_or_default();
            // "忽略续跑"用户输入（gateway waiting 分支：纯文本不再充当答卷）
            let deferred_input: Option<String> = job
                .payload
                .as_ref()
                .and_then(|p| p.get("deferredInput"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            let Some(run) = latest_run(&deps.db, project_id).await? else {
                anyhow::bail!("Resume 失败：项目 {project_id} 无 run 记录");
            };

            // 陈旧/重试 Resume 防误伤：run 已离开 waiting 时本 job 视为过期——
            // - 终态：双通道重复入队（问卷提交 + chat 文本续跑），首轮已收口，静默作废
            // - running：崩溃重试场景，首轮已消费决策并清空 state，restore 走 running
            //   分支从 checkpoint 续跑（决策已在历史 tool 消息里），不再核对/注入
            if run.status != "waiting" {
                deps.queue.complete(job.id, job.claimed_at).await?;
                return Ok(());
            }

            // G6 二次核对（确定性步骤，ADR-009）：decisions 必须与 run.state.suspendedCalls
            // 的全部 toolUseId 一致，不一致/为空 → run failed + NOTIFY，杜绝
            // "答案落库但 Agent 没收到"或"空决策静默续跑"
            let orig_suspended: Vec<serde_json::Value> = run
                .state
                .as_ref()
                .and_then(|s| s.get("suspendedCalls"))
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let suspended_ids: Vec<String> = orig_suspended
                .iter()
                .filter_map(|sc| {
                    sc.get("toolUseId")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                })
                .collect();
            let decision_ids: std::collections::HashSet<&str> =
                decisions.iter().map(|d| d.tool_use_id.as_str()).collect();
            let covered = suspended_ids
                .iter()
                .all(|id| decision_ids.contains(id.as_str()))
                && decisions
                    .iter()
                    .all(|d| suspended_ids.iter().any(|sid| sid == &d.tool_use_id));
            if !covered {
                let error = "答卷决策不完整：decisions 与挂起调用不一致，拒绝续跑".to_string();
                finish_run(&deps.db, project_id, "failed", Some(error.clone())).await?;
                // ADR-010：收口不动问卷，collecting 轮等待用户作答
                deps.queue.fail(job.id, job.claimed_at, &error).await?;
                notify_event(
                    &deps.db,
                    &RunEvent {
                        project_id,
                        kind: EV_RUN_FAILED.to_string(),
                        payload: json!({ "error": error }),
                    },
                )
                .await?;
                return Ok(());
            }

            let store = RunStore::bind(&deps.db, project_id, run.id);
            let audit_dig = audit_domain::audit_digest(&deps.db, project_id).await?;
            let mut session = build_session(deps, project_id, &mode, run.batch, None, audit_dig);
            let registry = if mode == MODE_INTERVIEW {
                ToolRegistry::interview()
            } else {
                ToolRegistry::v1()
            };
            let engine = LoopEngine::new(Arc::clone(&provider), registry, Some(store))
                .with_db(deps.db.clone())
                .with_llm(Arc::clone(&deps.llm))
                .with_text_sink(notifier.sink())
                .with_tool_sink(notifier.tool_sink())
                .with_decisions(decisions)
                .with_deferred_input(deferred_input.clone());
            // Resume 走空输入：consume_and_replay 注入决策
            // engine 错误转 Failed 收口，保证事件送达
            let outcome = match engine.run(&mut session, "").await {
                Ok(o) => o,
                Err(e) => LoopOutcome::Failed {
                    error: format!("engine 执行失败: {e:#}"),
                },
            };
            (
                outcome,
                RunCoord {
                    id: run.id,
                    batch: run.batch,
                    turn: Some(run.turn),
                    deferred_input,
                    orig_suspended,
                },
            )
        }
    };

    let coord = outcome.1;
    notifier.flush();

    // 状态回写与事件（挂起是正常收口，job 正常完成）
    match outcome.0 {
        LoopOutcome::Completed { text } => {
            // "忽略续跑"收口判定：用户文本续跑完成后，若挂起问题仍未作答（问卷轮
            // 仍 collecting）→ 自动重回 HITL 挂起态——问题不作废，前端占位条恢复，
            // 答卷接口的补答 Resume 随后按常规通道注入
            if coord.deferred_input.is_some()
                && !coord.orig_suspended.is_empty()
                && questionnaire::has_collecting_round(&deps.db, project_id, coord.id).await?
            {
                let active = RunActive {
                    id: Set(coord.id),
                    status: Set("waiting".to_string()),
                    state: Set(Some(json!({ "suspendedCalls": coord.orig_suspended }))),
                    updated_at: Set(now_millis()),
                    ..Default::default()
                };
                active.update(&deps.db).await?;
                deps.queue.complete(job.id, job.claimed_at).await?;
                notify_event(
                    &deps.db,
                    &RunEvent {
                        project_id,
                        kind: EV_AGENT_SUSPENDED.to_string(),
                        payload: coord.orig_suspended.into(),
                    },
                )
                .await?;
                return Ok(());
            }
            finish_run(&deps.db, project_id, "completed", Some(text.clone())).await?;
            // 收口审计（ADR-015 决策 1）：状态回写之后、queue.complete 之前——
            // 审计失败不影响已完成的 run 状态（旁路资产，降级为日志告警）。
            // 跳过规则：① interview 模式跳过（ADR-020：interview 审计已前置为 wrap-up
            // 出卡硬闸门——interview_question 工具内联触发，片段级短 run 收口处再跑一次
            // 是成本/记录双爆炸，维持 ADR-018 的成本否决、推翻其闸门否决）；
            // ② 本 run 已有 gate=AllClosed 的 active 审计（baseline_seal / wrap_up 工具
            // 内联审计产物）时不再重复审计
            if mode == MODE_INTERVIEW {
                tracing::debug!(
                    project_id,
                    run_id = coord.id,
                    "收口审计跳过：interview 模式（ADR-020：审计已前置为 wrap-up 闸门）"
                );
            } else {
                let already_closed = match audit_domain::run_audit_all_closed(
                    &deps.db, project_id, coord.id,
                )
                .await
                {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::warn!(error = %e, project_id, run_id = coord.id, "收口审计跳过判定失败，按未跳过处理");
                        false
                    }
                };
                if already_closed {
                    tracing::debug!(
                        project_id,
                        run_id = coord.id,
                        "收口审计跳过：本 run 内联审计已 AllClosed"
                    );
                } else {
                    match auditor::run_audit(
                        &deps.db,
                        &deps.llm,
                        project_id,
                        coord.id,
                        coord.batch,
                        coord.turn.unwrap_or(0),
                    )
                    .await
                    {
                        Ok(AuditOutcome::Recorded {
                            audit_id,
                            gate,
                            closed_count,
                            gap_count,
                        }) => {
                            notify_event(
                                &deps.db,
                                &RunEvent {
                                    project_id,
                                    kind: EV_AUDIT_COMPLETED.to_string(),
                                    payload: json!({
                                        "auditId": audit_id,
                                        "closedCount": closed_count,
                                        "gapCount": gap_count,
                                        "gate": gate.as_str(),
                                    }),
                                },
                            )
                            .await?;
                        }
                        Ok(AuditOutcome::Skipped { reason }) => {
                            tracing::debug!(project_id, run_id = coord.id, reason = %reason, "收口审计跳过");
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, project_id, run_id = coord.id, "收口审计失败，gate 将拦定稿");
                        }
                    }
                }
            }
            deps.queue.complete(job.id, job.claimed_at).await?;
            notify_event(
                &deps.db,
                &RunEvent {
                    project_id,
                    kind: EV_RUN_FINISHED.to_string(),
                    payload: json!({ "status": "completed", "summary": text }),
                },
            )
            .await?;
        }
        LoopOutcome::Suspended {
            text,
            suspended_calls,
        } => {
            // 时序红线：先出卷、后 complete——崩溃若落在 complete 前，job 未完成会被
            // 重试，幂等 ensure 自愈；若先 complete 再出卷，"job 已完成但问卷未落库"
            // 的窗口不可恢复（run 永久 waiting 且无问卷轮次，用户无法作答）
            let mut snapshots: Vec<questionnaire::SuspendSnapshot> =
                suspended_calls.iter().map(snapshot_from_call).collect();
            // 翻译者（ADR-016）：出卷前人话化题面，插在 complete 之前——
            // 崩溃窗口语义与现有时序红线一致（complete 前崩溃 job 重试，幂等
            // ensure 自愈）。翻译失败是增强层故障：全量回退（display 保持 None）
            // 照常出卷，禁止 fail run。摘要上下文用本轮收口 text（零额外取数）。
            let source: Vec<translator::SourceQuestion> = snapshots
                .iter()
                .flat_map(|s| {
                    s.questions.iter().map(|q| translator::SourceQuestion {
                        key: q.key.clone(),
                        text: q.text.clone(),
                        options: q.options.clone(),
                    })
                })
                .collect();
            let translated: Vec<translator::TranslatedQuestion> =
                match translator::translate_questions(
                    &deps.llm,
                    deps.cfg.llm.translator_model.as_deref(),
                    &text,
                    &source,
                )
                .await
                {
                    Ok(Some(out)) => out,
                    Ok(None) => vec![],
                    Err(e) => {
                        tracing::warn!(error = %e, project_id, run_id = coord.id, "翻译者调用环境故障，回退原版题面");
                        vec![]
                    }
                };
            // 按下标顺序回填（输出顺序 == 输入顺序 = 快照扁平化顺序，无 key 匹配歧义）
            let mut t_iter = translated.into_iter();
            for snap in &mut snapshots {
                for q in &mut snap.questions {
                    if let Some(t) = t_iter.next() {
                        q.display_text = Some(t.display_text);
                        q.display_options = t.display_options;
                    }
                }
            }
            // 轮次聚合用途：任一挂起调用是定稿确认（purpose=baseline_seal）→ 定稿卷
            let round_purpose = if snapshots
                .iter()
                .any(|s| s.purpose == RoundPurpose::BaselineSeal)
            {
                RoundPurpose::BaselineSeal
            } else {
                RoundPurpose::Ask
            };
            questionnaire::ensure_rounds_on_suspend(
                &deps.db,
                questionnaire::SuspendContext {
                    project_id,
                    run_id: coord.id,
                    batch: coord.batch,
                    turn: coord.turn,
                    summary: Some(text.as_str()),
                    purpose: round_purpose,
                },
                &snapshots,
            )
            .await?;
            deps.queue.complete(job.id, job.claimed_at).await?;
            notify_event(
                &deps.db,
                &RunEvent {
                    project_id,
                    kind: EV_AGENT_SUSPENDED.to_string(),
                    payload: serde_json::to_value(&suspended_calls)?,
                },
            )
            .await?;
        }
        LoopOutcome::BudgetExhausted {
            turns,
            cost_cny,
            partial,
        } => {
            finish_run(
                &deps.db,
                project_id,
                "budget_exhausted",
                Some(partial.clone()),
            )
            .await?;
            // ADR-010：预算耗尽收口不动问卷，collecting 轮等待用户作答
            deps.queue.complete(job.id, job.claimed_at).await?;
            notify_event(
                &deps.db,
                &RunEvent {
                    project_id,
                    kind: EV_RUN_FINISHED.to_string(),
                    payload: json!({
                        "status": "budget_exhausted",
                        "turns": turns,
                        "costCny": cost_cny,
                        "summary": partial
                    }),
                },
            )
            .await?;
        }
        LoopOutcome::Failed { error } => {
            // 原始报错落库（run.summary）：刷新后 run_status 回放可还原，前端可一键复制
            finish_run(&deps.db, project_id, "failed", Some(error.clone())).await?;
            // ADR-010：失败收口不动问卷，collecting 轮等待用户作答
            deps.queue.fail(job.id, job.claimed_at, &error).await?;
            notify_event(
                &deps.db,
                &RunEvent {
                    project_id,
                    kind: EV_RUN_FAILED.to_string(),
                    payload: json!({ "error": error }),
                },
            )
            .await?;
        }
    }
    Ok(())
}

/// 纪要文件在项目工作空间内的固定相对路径（文档是副产品：片段溯源真源在
/// meeting_fragments 表，本文件是纪要小节的累积视图）
const MINUTES_FILE: &str = "meeting-minutes.md";
/// 既有纪要尾部截取长度（字符）：传递给总结执行体作上下文延续
const MINUTES_TAIL_CHARS: usize = 4000;

/// 取字符串末尾 N 个字符（纪要尾部截取）
fn tail_chars(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    let start = chars.len().saturating_sub(n);
    chars[start..].iter().collect()
}

/// Summarize job 执行（ADR-017 决策 2）：读片段 → 纪要总结执行体 → 纪要小节
/// 追加进 workspace 纪要文件 → 片段行回写 summary → 纪要片段构造用户消息
/// （对话投影）落库 → 入队 Start run，实现"每片段实时驱动现有管线"。
///
/// Start 输入 = 纪要小节而非转写原文（转写原文只留 fragment.content 溯源，
/// 上下文增长被纪要压缩天然抑制）。job 失败不重试：Err（调用环境故障）直接
/// fail，片段行保留（summary 仍 None）可人工排查——不给 Summarize 设计自动
/// 重试，避免坏片段反复烧预算。
async fn run_summarize_job(deps: &WorkerDeps, job: &JobModel) -> anyhow::Result<()> {
    let project_id = job.project_id;
    // 1. 取片段（校验属于该项目）
    let fragment_id = job
        .payload
        .as_ref()
        .and_then(|p| p.get("fragmentId"))
        .and_then(|v| v.as_i64());
    let Some(fragment_id) = fragment_id else {
        deps.queue
            .fail(job.id, job.claimed_at, "payload 缺 fragmentId")
            .await?;
        return Ok(());
    };
    let Some(fragment) = FragmentEntity::find_by_id(fragment_id)
        .one(&deps.db)
        .await?
        .filter(|f| f.project_id == project_id)
    else {
        deps.queue
            .fail(job.id, job.claimed_at, "片段不存在")
            .await?;
        return Ok(());
    };

    // 2. 既有纪要尾部（不存在按空）
    let ws = WorkspaceFs::open(&deps.cfg.workspace_root, project_id);
    let prev_minutes = if ws.exists(MINUTES_FILE).await? {
        String::from_utf8_lossy(&ws.read(MINUTES_FILE).await?).to_string()
    } else {
        String::new()
    };
    let prev_tail = if prev_minutes.is_empty() {
        None
    } else {
        Some(tail_chars(&prev_minutes, MINUTES_TAIL_CHARS))
    };

    // 3. 纪要总结执行体（agent 层）：Ok(None) 回退原文——纪要是增强不是闸门
    let section = match summarizer::summarize_fragment(
        &deps.llm,
        deps.cfg.llm.summarizer_model.as_deref(),
        SummarizeInput {
            prev_minutes_tail: prev_tail.as_deref(),
            fragment_seq: fragment.seq,
            fragment_text: &fragment.content,
        },
    )
    .await
    {
        Err(e) => {
            // 调用环境故障：fail job（不重试），片段行保留可人工排查
            deps.queue
                .fail(job.id, job.claimed_at, &format!("纪要总结调用环境故障: {e:#}"))
                .await?;
            return Ok(());
        }
        Ok(Some(section)) => section,
        Ok(None) => {
            tracing::warn!(
                project_id,
                fragment_id = fragment.id,
                seq = fragment.seq,
                "纪要总结失败，回退原文片段"
            );
            format!(
                "### 片段 {}（纪要总结失败，原文）\n{}",
                fragment.seq, fragment.content
            )
        }
    };

    // 4. 纪要文件写回（全量重写 = 既有内容 + "\n\n" + 小节）
    let new_minutes = if prev_minutes.is_empty() {
        section.clone()
    } else {
        format!("{prev_minutes}\n\n{section}")
    };
    ws.write(MINUTES_FILE, new_minutes.as_bytes()).await?;

    // 5. 片段行回写 summary（溯源：片段 ↔ 纪要小节绑定）
    FragmentActive {
        id: Set(fragment.id),
        summary: Set(Some(section.clone())),
        ..Default::default()
    }
    .update(&deps.db)
    .await?;

    // 6. 用户消息投影落库（消息表是对话历史真源，纪要文件是文档副产品）
    let latest = latest_run(&deps.db, project_id).await?;
    let batch = latest.as_ref().map(|r| r.batch + 1).unwrap_or(1);
    let content = format!(
        "以下是会议纪要片段（第 {} 段），请结合此前上下文继续推进：\n{}",
        fragment.seq, section
    );
    let msg = MsgActive {
        id: Set(crate::shared::models::base::next_id()),
        project_id: Set(project_id),
        role: Set(MessageRole::User),
        content: Set(json!([{ "type": "text", "text": content }])),
        run_id: Set(None),
        batch: Set(Some(batch)),
        turn: Set(None),
        created_at: Set(now_millis()),
    };
    msg.insert(&deps.db).await?;

    // 7. 入队 Start（payload 语义同 post_chat Start 路径，不指定 provider/model：
    //    会议驱动走配置默认，与问卷延续 run 默认值语义一致）→ 下轮 claim 消费
    //    （串行闸口保证总结与 run 互斥，ADR-017 决策 6）
    deps.queue
        .enqueue(crate::shared::queue::NewJob {
            project_id,
            kind: JobKind::Start,
            payload: Some(json!({ "content": content, "batch": batch })),
        })
        .await?;
    deps.queue.complete(job.id, job.claimed_at).await?;
    tracing::info!(
        project_id,
        fragment_id = fragment.id,
        seq = fragment.seq,
        batch,
        "纪要片段已总结并入队 Start"
    );
    Ok(())
}

/// 原型生成 job（ADR-021/024）：独立 run 语义（batch=0，聊天流不呈现其消息与卡片）。
/// 流程：payload 解析（迭代桩）→ fail-fast 输入装配（建 run 前，数据异常不产生
/// run 记录）→ 建 run batch=0 → 脚手架落位 + node_modules 预飞 → LoopEngine
/// 一次性跑完（batch=0 节流 sink 以 agent_delta 送达前端原型抽屉）→ Completed
/// 收口 worker 侧兜底构建（构建不过绝不登记，ADR-024 决策 4）→ dist 子目录搬运
/// 登记（登记由 worker 收口而非模型权）；落位/构建/登记失败 → run failed +
/// fail job（不可恢复态，同收口通道）。LLM 用系统默认配置（provider 由 run_one
/// 已解析）。
async fn run_prototype_job(
    deps: &WorkerDeps,
    job: &JobModel,
    provider: Arc<dyn crate::agent::provider::LlmProvider>,
) -> anyhow::Result<()> {
    let project_id = job.project_id;

    // 1. payload 解析：baselineId 必填；instruction 迭代分支桩（v1 恒 None）
    let baseline_id = job
        .payload
        .as_ref()
        .and_then(|p| p.get("baselineId"))
        .and_then(|v| v.as_i64());
    let instruction = job
        .payload
        .as_ref()
        .and_then(|p| p.get("instruction"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let Some(baseline_id) = baseline_id else {
        deps.queue
            .fail(job.id, job.claimed_at, "payload 缺 baselineId")
            .await?;
        return Ok(());
    };
    // 迭代占位（ADR-021）：instruction 有值语义 = 对既有原型增量修改，v1 未实现。
    // 分支桩占位即分支已存在，将来实现替换桩体
    if instruction.is_some() {
        let error = "原型对话迭代未实现（ADR-021 占位）".to_string();
        deps.queue.fail(job.id, job.claimed_at, &error).await?;
        notify_event(
            &deps.db,
            &RunEvent {
                project_id,
                kind: EV_RUN_FAILED.to_string(),
                payload: json!({ "batch": 0, "error": error }),
            },
        )
        .await?;
        return Ok(());
    }

    // 2. fail-fast 前置（建 run 之前）：输入装配失败属数据异常，不产生 run 记录
    let ws = WorkspaceFs::open(&deps.cfg.workspace_root, project_id);
    let inputs = match prototype_prompt::collect_inputs(&deps.db, &ws, baseline_id).await {
        Ok(i) => i,
        Err(e) => {
            let error = format!("原型输入装配失败: {e:#}");
            tracing::warn!(project_id, baseline_id, error = %e, "原型输入装配失败");
            deps.queue.fail(job.id, job.claimed_at, &error).await?;
            notify_event(
                &deps.db,
                &RunEvent {
                    project_id,
                    kind: EV_RUN_FAILED.to_string(),
                    payload: json!({ "batch": 0, "error": error }),
                },
            )
            .await?;
            return Ok(());
        }
    };

    // 3. 建 run（batch=0 专属系统管线批次；聊天 batch 从 1 起，无冲突）
    let store = RunStore::new(&deps.db, project_id, 0).await?;
    notify_event(
        &deps.db,
        &RunEvent {
            project_id,
            kind: EV_RUN_STARTED.to_string(),
            payload: json!({ "runId": store.run_id(), "batch": 0 }),
        },
    )
    .await?;

    // 4. 脚手架落位 + node_modules 预飞（ADR-024，替代旧 write_assets/write_seeds 种子落位）：
    //    先落脚手架再预装依赖；失败 = run failed（与 LLM 失败同收口通道，防 run 悬挂
    //    running、job 悬挂 claimed）。abs_work_dir 经 ws.project_root() 派生，与
    //    WorkspaceFs 同根推导不引入第二个路径真相源
    let build_cfg = PrototypeBuildCfg {
        npm_path: deps.cfg.prototype.npm_path.clone(),
        build_timeout_secs: deps.cfg.prototype.build_timeout_secs,
    };
    let abs_work_dir = ws.project_root().join(PROTOTYPE_WORK_DIR);
    let prepared: anyhow::Result<()> = async {
        let scaffold_root = std::path::PathBuf::from(&deps.cfg.prototype.scaffold_root);
        let copied = scaffold::install_scaffold(&ws, &scaffold_root).await?;
        tracing::info!(project_id, baseline_id, copied, "脚手架落位完成");
        scaffold::ensure_node_modules(&abs_work_dir, &deps.cfg.prototype).await?;
        Ok(())
    }
    .await;
    if let Err(e) = prepared {
        let error = format!("原型脚手架落位失败: {e:#}");
        tracing::warn!(
            project_id,
            run_id = store.run_id(),
            error = %e,
            "原型脚手架落位失败"
        );
        finish_run_by_id(&deps.db, store.run_id(), "failed", Some(error.clone())).await?;
        deps.queue.fail(job.id, job.claimed_at, &error).await?;
        notify_event(
            &deps.db,
            &RunEvent {
                project_id,
                kind: EV_RUN_FAILED.to_string(),
                payload: json!({ "runId": store.run_id(), "batch": 0, "error": error }),
            },
        )
        .await?;
        return Ok(());
    }

    // 5. 装配：单工具 registry + 系统提示词 + 干净上下文（不继承聊天/旧原型历史，
    //    输入已装配进提示词）；挂 batch=0 节流 sink = 过程流（思考/正文/工具名）
    //    以 agent_delta 送达前端原型抽屉（聊天页按 batch===0 过滤忽略）
    let notifier = ThrottledNotifier::with_batch(&deps.db, project_id, Some(0));
    let config = SessionConfig {
        system_prompt: prototype_prompt::build_prototype_system_prompt(&inputs),
        workspace_root: deps.cfg.workspace_root.clone(),
        max_turns: deps.cfg.agent_max_turns,
        max_cost_cny: deps.cfg.agent_max_cost_cny,
    };
    let mut session = Session::new(project_id, config, 0);
    session.restored = Some(CheckpointRestore {
        status: "running".to_string(),
        batch: 0,
        turn: 0,
        total_turns: 0,
        cost_cny: 0.0,
        state: None,
        messages: Vec::new(),
    });
    let engine = LoopEngine::new(provider, ToolRegistry::prototype(), Some(store.clone()))
        .with_db(deps.db.clone())
        .with_llm(Arc::clone(&deps.llm))
        .with_prototype_build(build_cfg.clone())
        .with_text_sink(notifier.sink())
        .with_tool_sink(notifier.tool_sink());
    // engine 错误转 Failed 收口，保证事件送达
    // 开工用户消息非空：GLM/Zai 拒绝 system-only messages（1214），且指令显式化
    let outcome = match engine
        .run(&mut session, prototype_prompt::KICKOFF_PROMPT)
        .await
    {
        Ok(o) => o,
        Err(e) => LoopOutcome::Failed {
            error: format!("engine 执行失败: {e:#}"),
        },
    };
    // 收口前冲出 sink 缓冲（句末标点未触发的残余增量）
    notifier.flush();

    // 6. 收口（run 按 id 直写：finish_run 的 latest_run 按 batch 降序会命中聊天 run，
    //    batch=0 永远排最后，不能用）
    match outcome {
        LoopOutcome::Completed { text } => {
            // 收口 worker 侧兜底构建（ADR-024 决策 4）：不能信任"agent 说过 build 过"——
            // 模型可能谎报或最后一批改动后忘跑；worker 幂等重跑一次保证 dist 与源码
            // 一致，构建不通过绝不登记（TSX 质量闸门），失败与 LLM 失败同收口通道
            match prototype_support::run_build(&abs_work_dir, &build_cfg).await {
                Err(build_err) => {
                    let error = format!("原型收口构建失败: {build_err:#}");
                    tracing::warn!(
                        project_id,
                        run_id = store.run_id(),
                        error = %build_err,
                        "原型收口构建失败"
                    );
                    finish_run_by_id(&deps.db, store.run_id(), "failed", Some(error.clone()))
                        .await?;
                    deps.queue.fail(job.id, job.claimed_at, &error).await?;
                    notify_event(
                        &deps.db,
                        &RunEvent {
                            project_id,
                            kind: EV_RUN_FAILED.to_string(),
                            payload: json!({ "runId": store.run_id(), "batch": 0, "error": error }),
                        },
                    )
                    .await?;
                }
                Ok(_) => {
                    // 登记口径收窄到 dist（ADR-024）：产物目录只含自包含构建产物
                    // （可预览），TSX 源码留 workspace 供对话迭代（ADR-021 占位）复用，
                    // 不进 artifacts
                    let registered = artifact_domain::register_prototype(
                        &deps.db,
                        &ws,
                        PrototypeRegisterInput {
                            source_dir_rel_path: format!("{PROTOTYPE_WORK_DIR}/dist"),
                            baseline_id,
                        },
                    )
                    .await;
                    match registered {
                        Ok(artifact) => {
                            finish_run_by_id(
                                &deps.db,
                                store.run_id(),
                                "completed",
                                Some(text.clone()),
                            )
                            .await?;
                            deps.queue.complete(job.id, job.claimed_at).await?;
                            notify_event(
                                &deps.db,
                                &RunEvent {
                                    project_id,
                                    kind: EV_RUN_FINISHED.to_string(),
                                    payload: json!({
                                        "runId": store.run_id(),
                                        "batch": 0,
                                        "status": "completed",
                                        "artifactId": artifact.id,
                                        "summary": text,
                                    }),
                                },
                            )
                            .await?;
                            tracing::info!(
                                project_id,
                                run_id = store.run_id(),
                                artifact_id = artifact.id,
                                baseline_id,
                                "原型生成完成并已登记"
                            );
                        }
                        Err(e) => {
                            let error = format!("原型登记失败: {e:#}");
                            tracing::warn!(
                                project_id,
                                run_id = store.run_id(),
                                error = %e,
                                "原型登记失败"
                            );
                            finish_run_by_id(
                                &deps.db,
                                store.run_id(),
                                "failed",
                                Some(error.clone()),
                            )
                            .await?;
                            deps.queue.fail(job.id, job.claimed_at, &error).await?;
                            notify_event(
                                &deps.db,
                                &RunEvent {
                                    project_id,
                                    kind: EV_RUN_FAILED.to_string(),
                                    payload: json!({
                                        "runId": store.run_id(),
                                        "batch": 0,
                                        "error": error
                                    }),
                                },
                            )
                            .await?;
                        }
                    }
                }
            }
        }
        LoopOutcome::BudgetExhausted {
            turns,
            cost_cny,
            partial,
        } => {
            finish_run_by_id(
                &deps.db,
                store.run_id(),
                "budget_exhausted",
                Some(partial.clone()),
            )
            .await?;
            deps.queue.complete(job.id, job.claimed_at).await?;
            notify_event(
                &deps.db,
                &RunEvent {
                    project_id,
                    kind: EV_RUN_FINISHED.to_string(),
                    payload: json!({
                        "runId": store.run_id(),
                        "batch": 0,
                        "status": "budget_exhausted",
                        "turns": turns,
                        "costCny": cost_cny,
                        "summary": partial,
                    }),
                },
            )
            .await?;
        }
        // Suspended 结构上不可能（registry 无 ask_user），防御处理同 Failed
        LoopOutcome::Failed { error } => {
            finish_run_by_id(&deps.db, store.run_id(), "failed", Some(error.clone())).await?;
            deps.queue.fail(job.id, job.claimed_at, &error).await?;
            notify_event(
                &deps.db,
                &RunEvent {
                    project_id,
                    kind: EV_RUN_FAILED.to_string(),
                    payload: json!({ "runId": store.run_id(), "batch": 0, "error": error }),
                },
            )
            .await?;
        }
        LoopOutcome::Suspended { .. } => {
            let error = "原型 run 异常挂起（结构上不应发生）".to_string();
            finish_run_by_id(&deps.db, store.run_id(), "failed", Some(error.clone())).await?;
            deps.queue.fail(job.id, job.claimed_at, &error).await?;
            notify_event(
                &deps.db,
                &RunEvent {
                    project_id,
                    kind: EV_RUN_FAILED.to_string(),
                    payload: json!({ "runId": store.run_id(), "batch": 0, "error": error }),
                },
            )
            .await?;
        }
    }
    Ok(())
}

/// run 收口状态回写（按 run id 直写，原型 batch=0 run 专用——latest_run 按 batch
/// 降序会命中聊天 run）
async fn finish_run_by_id(
    db: &DatabaseConnection,
    run_id: i64,
    status: &str,
    summary: Option<String>,
) -> anyhow::Result<()> {
    let active = RunActive {
        id: Set(run_id),
        status: Set(status.to_string()),
        updated_at: Set(now_millis()),
        ..Default::default()
    };
    active.update(db).await?;
    if let Some(s) = summary {
        let with_summary = RunActive {
            id: Set(run_id),
            summary: Set(Some(s)),
            ..Default::default()
        };
        with_summary.update(db).await?;
    }
    Ok(())
}

/// run 坐标（Start/Resume 分支各自捕获，Suspended/finish 分支不重新查库推断）
struct RunCoord {
    id: i64,
    batch: i32,
    turn: Option<i32>,
    /// "忽略续跑"用户输入（Resume defer 场景，收口后判定自动重挂起）
    deferred_input: Option<String>,
    /// Resume 前捕获的挂起调用（wire 格式，自动重挂起时原样恢复 run.state）
    orig_suspended: Vec<serde_json::Value>,
}

/// SuspendedCall → 出卷快照（questionnaire.rs 不依赖 agent 类型细节，便于单测构造）。
/// purpose 自 ask_user args 透传（缺省 ask；baseline_seal = 定稿确认卷）。
pub(crate) fn snapshot_from_call(
    sc: &crate::agent::session::SuspendedCall,
) -> questionnaire::SuspendSnapshot {
    let purpose = if sc.args.get("purpose").and_then(|v| v.as_str()) == Some("baseline_seal") {
        RoundPurpose::BaselineSeal
    } else {
        RoundPurpose::Ask
    };
    let questions = sc
        .args
        .get("questions")
        .and_then(|q| q.as_array())
        .map(|qs| {
            qs.iter()
                .enumerate()
                .map(|(i, q)| questionnaire::QuestionDraft {
                    // question_id 缺省回退"调用 id-下标"（多调用挂起下跨调用不碰撞，
                    // 与 chat.rs question_keys_of 的匹配规则同源）
                    key: q
                        .get("question_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("{}-{i}", sc.tool_use_id)),
                    text: q
                        .get("text")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    options: q.get("options").and_then(|o| o.as_array()).map(|arr| {
                        arr.iter()
                            .filter_map(|o| o.as_str().map(|s| s.to_string()))
                            .collect()
                    }),
                    multi_select: q
                        .get("multi_select")
                        .and_then(|m| m.as_bool())
                        .unwrap_or(false),
                    // 人话版由翻译者回填（Suspended 分支），快照侧初始 None
                    display_text: None,
                    display_options: None,
                })
                .collect()
        })
        .unwrap_or_default();
    questionnaire::SuspendSnapshot {
        tool_use_id: sc.tool_use_id.clone(),
        questions,
        purpose,
    }
}

/// Resume payload 决策项（serde 中间结构）
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResumeDecision {
    tool_use_id: String,
    value: Option<String>,
}

/// 构建会话（system prompt / 工作空间准备 / 摘要注入）
///
/// `mode == "interview"`（ADR-018）：装配访谈提示词与短轮次预算
/// （interview-max-turns，片段驱动短 run 的成本闸门），审计 digest 注入短路；
/// `prior_answers_digest` 非空时追加到 system prompt 末尾——questionnaire 模式
/// 是问卷摘要（Q3：避免重复提问），interview 模式是未闭合题卡摘要（闭合机制
/// 修订：引导 interview_answer 闭合，队列由表状态决定）。审计摘要仅
/// questionnaire 模式（ADR-015 决策 5 跨轮存活消费端）。两段注入复用同一
/// system_prompt 通道。system prompt 运行时注入不落库（checkpoint 恢复时
/// 防御性剔除首条 system 消息）。
pub(crate) fn build_session(
    deps: &WorkerDeps,
    project_id: i64,
    mode: &str,
    start_batch: i32,
    prior_answers_digest: Option<String>,
    audit_digest: Option<String>,
) -> Session {
    let (system_prompt, max_turns) = if mode == MODE_INTERVIEW {
        let mut system_prompt = INTERVIEW_SYSTEM_PROMPT.to_string();
        if let Some(digest) = prior_answers_digest {
            system_prompt.push_str(&format!(
                "\n\n以下是本项目尚未闭合的题卡（避免重复出卡）：\n{digest}\n\
                 这些是还没闭合的问题——若最新输入已能回答其中某些，调用 interview_answer \
                 闭合（附答案摘要，须来自输入内容）；不能回答的保留，只需出新问题卡或 listen。"
            ));
        }
        (system_prompt, deps.cfg.agent_interview_max_turns)
    } else {
        let mut system_prompt = SYSTEM_PROMPT.to_string();
        if let Some(digest) = prior_answers_digest {
            system_prompt.push_str(&format!(
                "\n\n以下是本项目此前问卷已确认的客户回答与当前未闭合的待澄清问题（避免重复提问）：\n{digest}\n\
                 未闭合问题的答案若已能从本轮输入内容中得出，调用 questionnaire_answer 工具闭合；\
                 仍需用户表态的才发新问卷。"
            ));
        }
        if let Some(digest) = audit_digest {
            system_prompt.push_str(&format!(
                "\n\n当前完整性审计（七维，每轮收口自动更新）：\n{digest}\n提问选题必须优先消化上述缺口。"
            ));
        }
        (system_prompt, deps.cfg.agent_max_turns)
    };
    let config = SessionConfig {
        system_prompt,
        workspace_root: deps.cfg.workspace_root.clone(),
        max_turns,
        max_cost_cny: deps.cfg.agent_max_cost_cny,
    };
    Session::new(project_id, config, start_batch)
}

/// 项目管线模式（projects.mode；项目不存在时回退 questionnaire 默认值）
async fn project_mode(db: &DatabaseConnection, project_id: i64) -> anyhow::Result<String> {
    Ok(project::Entity::find_by_id(project_id)
        .one(db)
        .await?
        .map(|p| p.mode)
        .unwrap_or_else(|| crate::shared::interview_domain::MODE_QUESTIONNAIRE.to_string()))
}

/// 取项目片段（跨项目防御：id 不属于本项目视为不存在）
async fn load_fragment(
    db: &DatabaseConnection,
    project_id: i64,
    fragment_id: i64,
) -> anyhow::Result<Option<FragmentModel>> {
    Ok(FragmentEntity::find_by_id(fragment_id)
        .one(db)
        .await?
        .filter(|f| f.project_id == project_id))
}

/// 首问角色校准编排（ADR-018 决策 4，IO 在 runner、纯函数下沉 interview_domain）：
/// 1. projects.speaker_map 非 None → 直接返回（已校准，校准只发生一次）
/// 2. 查历史最近一张 ask 态题卡（无 → None）
/// 3. calibrate_speakers(题卡文本, fragment.segments)
/// 4. Some(map) → 写 projects.speaker_map 并返回；未命中不写库，下个片段重试
pub(crate) async fn ensure_speaker_calibration(
    deps: &WorkerDeps,
    project_id: i64,
    fragment: &FragmentModel,
) -> anyhow::Result<Option<SpeakerMap>> {
    let Some(proj) = project::Entity::find_by_id(project_id)
        .one(&deps.db)
        .await?
    else {
        return Ok(None);
    };
    if let Some(v) = &proj.speaker_map
        && let Ok(map) = serde_json::from_value::<SpeakerMap>(v.clone())
    {
        return Ok(Some(map));
    }
    let rows = MsgEntity::find()
        .filter(MsgColumn::ProjectId.eq(project_id))
        .filter(MsgColumn::Role.eq(MessageRole::Tool))
        .order_by_desc(MsgColumn::Id)
        .all(&deps.db)
        .await?;
    let card = rows.iter().find_map(|m| {
        interview_domain::parse_question_card(&m.content)
            .filter(|c| c.status == QuestionCardStatus::Ask)
    });
    let Some(card) = card else {
        return Ok(None);
    };
    let Some(segments) = fragment_segments(fragment) else {
        return Ok(None);
    };
    let mut card_text = card.main.clone();
    for f in &card.follow_ups {
        card_text.push('\n');
        card_text.push_str(f);
    }
    let Some(map) = interview_domain::calibrate_speakers(&card_text, &segments) else {
        tracing::debug!(
            project_id,
            fragment_id = fragment.id,
            "首问匹配未命中，保持未校准"
        );
        return Ok(None);
    };
    let value = serde_json::to_value(&map)?;
    project::ActiveModel {
        id: sea_orm::Set(proj.id),
        speaker_map: sea_orm::Set(Some(value)),
        updated_at: sea_orm::Set(now_millis()),
        ..Default::default()
    }
    .update(&deps.db)
    .await?;
    tracing::info!(project_id, fragment_id = fragment.id, fde = ?map.fde, "说话人角色已校准");
    Ok(Some(map))
}

/// 片段 segments JSON → 校准候选（缺列/空分段 → None）
fn fragment_segments(fragment: &FragmentModel) -> Option<Vec<SegmentRef>> {
    let arr = fragment.segments.as_ref()?.as_array()?;
    let out: Vec<SegmentRef> = arr
        .iter()
        .filter_map(|seg| {
            Some(SegmentRef {
                speaker: seg.get("speaker")?.as_str()?.to_string(),
                text: seg.get("text")?.as_str()?.to_string(),
            })
        })
        .collect();
    if out.is_empty() { None } else { Some(out) }
}

/// 校准产物回填用户消息渲染：片段用户消息以校准后的角色标注重渲染并就地更新
/// （gateway 上报时按未校准/旧映射渲染；run 启动前校准生效后消息文本必须一致，
/// 否则模型看到的仍是原样 ASR 标签）。渲染结果未变化时跳过写库。
pub(crate) async fn apply_calibrated_render(
    db: &DatabaseConnection,
    project_id: i64,
    batch: i32,
    fragment: &FragmentModel,
    map: &SpeakerMap,
) -> anyhow::Result<()> {
    let map_value = serde_json::to_value(map)?;
    let rendered = interview_domain::render_fragment_turn(fragment, Some(&map_value));
    let Some(msg) = MsgEntity::find()
        .filter(MsgColumn::ProjectId.eq(project_id))
        .filter(MsgColumn::Batch.eq(batch))
        .filter(MsgColumn::Role.eq(MessageRole::User))
        .order_by_desc(MsgColumn::Id)
        .one(db)
        .await?
    else {
        return Ok(());
    };
    let current = msg
        .content
        .as_array()
        .and_then(|a| a.first())
        .and_then(|b| b.get("text"))
        .and_then(|t| t.as_str())
        .unwrap_or("");
    if current == rendered {
        return Ok(());
    }
    MsgActive {
        id: sea_orm::Set(msg.id),
        content: sea_orm::Set(json!([{ "type": "text", "text": rendered }])),
        ..Default::default()
    }
    .update(db)
    .await?;
    Ok(())
}

/// interview 模式历史折叠（无 LLM；questionnaire 模式不调用，ADR-018 步骤 07）：
/// - 只折叠 role=User 且文本以片段渲染模板前缀开头的消息（【访谈片段 seq=）
/// - assistant/tool 消息一律保留（题卡 ToolUse/ToolResult 对必须完整——
///   DeepSeek 配对校验与问答闭环都依赖它们，折叠会破坏配对）
/// - 折叠是读侧视图：每 run 恢复时重新折叠（幂等），checkpoint 落库仍是全量历史，
///   红线 §3（checkpoint 与业务同事务）零涉及
pub(crate) fn compact_interview_history(messages: &mut Vec<Message>, keep_recent: usize) {
    if messages.len() <= keep_recent {
        return;
    }
    let head_end = messages.len() - keep_recent;
    let fragment_count = messages[..head_end]
        .iter()
        .filter(|m| is_fragment_user_msg(m))
        .count();
    if fragment_count == 0 {
        return;
    }
    let summary = format!(
        "（此前 {fragment_count} 条访谈片段已省略；相关信息已实时沉淀至需求条目，\
         可用 requirement_query 查询。已出题卡见后续对话。）"
    );
    let mut out: Vec<Message> = Vec::with_capacity(messages.len());
    let mut replaced = false;
    for (i, m) in messages.drain(..).enumerate() {
        if i < head_end && is_fragment_user_msg(&m) {
            if !replaced {
                replaced = true;
                out.push(Message::user(summary.clone()));
            }
            continue;
        }
        out.push(m);
    }
    *messages = out;
}

/// 剥离用户消息文本的 [msg:id] 前缀（checkpoint 加载时注入，渲染原文在其后）
fn strip_msg_prefix(text: &str) -> &str {
    let t = text.trim_start();
    if let Some(rest) = t.strip_prefix("[msg:")
        && let Some(pos) = rest.find(']')
    {
        return rest[pos + 1..].trim_start();
    }
    t
}

/// 片段用户消息识别（渲染模板前缀锚定）
fn is_fragment_user_msg(m: &Message) -> bool {
    m.role == SchemaMessageRole::User
        && strip_msg_prefix(&m.text()).starts_with(interview_domain::FRAGMENT_TURN_PREFIX)
}

/// 项目最新 run（Resume 定位 + 状态判定）
async fn latest_run(
    db: &DatabaseConnection,
    project_id: i64,
) -> anyhow::Result<Option<agent_run::Model>> {
    Ok(agent_run::Entity::find()
        .filter(agent_run::Column::ProjectId.eq(project_id))
        .order_by_desc(agent_run::Column::Batch)
        .order_by_desc(agent_run::Column::Id)
        .one(db)
        .await?)
}

/// run 收口状态回写（completed / budget_exhausted / failed）
async fn finish_run(
    db: &DatabaseConnection,
    project_id: i64,
    status: &str,
    summary: Option<String>,
) -> anyhow::Result<()> {
    let Some(run) = latest_run(db, project_id).await? else {
        return Ok(());
    };
    let active = RunActive {
        id: Set(run.id),
        status: Set(status.to_string()),
        updated_at: Set(now_millis()),
        ..Default::default()
    };
    active.update(db).await?;
    if let Some(s) = summary {
        // summary 单独回写，避免覆盖 state 坐标
        let with_summary = RunActive {
            id: Set(run.id),
            summary: Set(Some(s)),
            ..Default::default()
        };
        with_summary.update(db).await?;
    }
    Ok(())
}

/// seed 用户消息为 Message（Start payload 场景的历史构造辅助；已由 gateway 落库）
pub fn seed_user_message(content: &str, batch: i32) -> Message {
    Message::user(content.to_string()).with_coord(Some(batch), None)
}

/// 工作空间准备（run 前）
pub async fn prepare_workspace(deps: &WorkerDeps, project_id: i64) -> anyhow::Result<()> {
    WorkspaceFs::open(&deps.cfg.workspace_root, project_id)
        .prepare()
        .await
}
