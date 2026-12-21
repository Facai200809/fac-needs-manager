# api-contract：API 契约（src/gateway/）

## REST 端点

| 端点 | 方法 | 行为描述 |
|------|------|---------|
| /api/projects | POST | multipart 创建项目（name 必填 / description / mode 可选 questionnaire（默认）/ interview，ADR-018，非法值 400）；项目 insert 与基线 #1 同事务挂接（ensure_initial_baseline，幂等，ADR-011"资产自诞生有归属"——interview 项目创建即预置 open 基线，requirement_write 守卫在首个片段 run 即满足）；附件落 WorkspaceFs uploads/；返回 201 ProjectOut |
| /api/projects | GET | 未删除项目列表（createdAt 降序） |
| /api/projects/{id} | GET | 项目详情；不存在返回 404 |
| /api/projects/{id} | PUT | 编辑项目（ProjectUpdateIn：name 去首尾空白后必填 / description）；返回 ProjectOut |
| /api/projects/{id} | DELETE | 软删除（deleted_at 置当前时间）；返回 204 |
| /api/projects/{id}/chat | POST | 发消息：消息先落库再入队（恢复历史必须已含）；可选 provider/model 字段按名指定 LLM（学 fac-ai-rs ADR-033 双表语义）；返回 202 ChatAck |
| /api/projects/{id}/chat | GET | 消息历史（createdAt,id 升序） |
| /api/projects/{id}/requirements | GET | 需求看板列表：query `view` 缺省 active（看板三列 = active/最新基线条目集，走 requirement_domain::list_requirements）；query `baselineId` 可选（指定基线条目集，服务端过滤，看板切基线用；缺省 active scope；未知/跨项目 id → 空集）；`view=retired` 已废弃筛选（全项目已删行，updated_at 降序，无基线过滤）；DTO 含 baselineId/originId（ADR-011 物化模型） |
| /api/projects/{id}/requirements/{rid} | GET | 需求详情，含 sources（追溯链）与 clarifications（澄清问答）；已删条目 404。sources 中 kind=fragment 的条目附 fragment 定位三要素 {seq, startSec, endSec}（查片段行富化，ADR-018 录音跳转依据；查不到的引用 fragment=null 不硬造） |
| /api/projects/{id}/requirements/{rid}/confirm | POST | 用户确认（确认权在人，ADR-004 修订；无 body）：drafted→confirmed，已确认幂等 200；不落 baseline_items（状态拍板不是内容变更）；成功 NOTIFY requirement_updated；错误映射：409 no_open_baseline / 404 not_found |
| /api/projects/{id}/requirements/{rid}/rollback | POST | 用户回退待确认（无 body）：confirmed→drafted 且 version+1；drafted → 409 not_confirmed；同上守卫与通知 |
| /api/projects/{id}/requirements/{rid}/retire | POST | 用户废弃：rationale 必填（空 → 400 rationale_required），人话理由落 baseline_items.rationale；软删 + 登记 retire，sources 豁免（唯一豁免口子给用户通道）；同上守卫与通知 |
| /api/projects/{id}/baselines | GET | 基线列表（变更周期容器，versionNo 降序，只读）：每条带 status(open/sealed)、变更登记 items、pendingCount（未 confirmed 条目数，现算不落列）；走 baseline_domain::list_with_progress |
| /api/projects/{id}/baselines/active | GET | 活跃基线（open；前端工作面板"当前周期"卡）：200 BaselineOut / 无 open 基线 204 |
| /api/projects/{id}/baselines/seal-blocked | GET | 定稿阻断展示态（确认权交互的持久化推导源）：领域服务 seal_blocked_status 推导——open 基线 + 已提交定稿确认卷 + 审计 AllClosed 但仍有 drafted 条目才 blocked=true，返回 {blocked, gapCount, unconfirmedCount}；前端刷新/重连据此重建"定稿被拦下"提示卡，SSE seal_blocked 只管实时提醒（审计 OpenGaps 是覆盖面问题，不出此卡；判定真源在库，不落独立状态副本） |
| /api/projects/{id}/baselines/{bid} | GET | 基线详情（含 items 与 pendingCount）；404 |
| /api/projects/{id}/artifacts | GET | 产物列表（ADR-012，只读，updated_at 降序；versionNo 由基线联查填充，产物自身无版本语义）：走 artifact_domain::list_artifacts；前端按 artifactType 分组渲染手风琴 |
| /api/projects/{id}/artifacts/{aid}/file | GET | 预览文件流：查登记行（跨项目不可见 404 兜底）→ WorkspaceFs 读 bytes → Content-Type 按扩展名推断（md→text/markdown；docx/pdf/xlsx/csv/txt 对应 MIME；其他 octet-stream）+ Content-Disposition: inline；路径只来自登记行（接口不收 relative_path 参数，预览无路径穿越面） |
| /api/projects/{id}/prototype | POST | 触发产品原型生成（ADR-021）：body {baselineId?, instruction?}（baselineId 缺省 = 最新 sealed 基线，指定时必须为该项目 sealed 基线否则 400；instruction 恒不传，对话迭代预留字段）；项目存在 404 兜底；入队 JobKind::prototype 走队列串行体系，返回 202 {jobId, baselineId}；重复触发不拒（覆盖语义，新 job 覆盖旧产物） |
| /api/projects/{id}/artifacts/{aid}/preview/{*path} | GET | 原型目录级静态预览（ADR-021）：根 = 登记入口 relative_path 的父目录（artifacts/prototype/baseline{n}/），{*path} 相对该根解析（空缺省 index.html）；路径校验沿用 WorkspaceFs 派生根红线（穿越/越界 404）；Content-Type 按扩展名（html/css/js/svg/png/json 等 MIME 映射）；供前端 iframe 嵌入；登记行跨项目不可见 404 兜底 |
| /api/projects/{id}/audits | GET | 完整性审计列表（ADR-015/ADR-014 窗口②，只读）：含 replaced 历史（审计演化可追溯），createdAt,id 降序；DTO 七维判定结构化（dimensions 由审计原文 JSON 解析，维度中文名服务端映射，前端零拷贝）；缺口项携带 gap_items 行级 id/status/closeNote（窗口②驳回按 id 定位） |
| /api/projects/{id}/audits/{auditId} | GET | 审计详情；不存在或跨项目 → 404 |
| /api/projects/{id}/gaps/{gapId}/close | POST | 窗口②缺口驳回闭合（ADR-014，body {note}）：note 必填非空（驳回必须带依据，空 → 400）；缺口不存在或跨项目 → 404；已 closed → 幂等 200（不覆写既有依据）；驳回即 close_gap（不引入独立"驳回"状态，"判 blank 有误"与"本期不做"都经此通道带依据闭合，区分只在 note 内容与前端文案）；close 后 gate_status 随之变化（下次 ask_user 出卷 / seal 判定生效），v1 不扩 SSE 面（前端拉取刷新） |
| /api/projects/{id}/stream | GET | SSE 实时流（见下） |
| /api/mobile/projects | GET | 移动端项目列表（安卓选项目入口）：与 /api/projects GET 同 handler（未删除项目，createdAt 降序 ProjectOut），经 /api/mobile 路由组 token 中间件 |
| /api/mobile/projects/{id}/meeting/transcript | POST | 移动端会议片段上行（ADR-017）：content 必填非空、上限 20000 字符（超限 400 该拆段，不静默截断）；seq=项目内 max+1；片段落库（summary=None 待总结）+ 入队 Summarize job（LLM 慢 IO 进 worker 队列与既有 run 串行体系）；返回 202 MeetingTranscriptAck |
| /api/mobile/projects/{id}/stream/questionnaires | GET | 移动端问卷专用 SSE（ADR-017）：回放段=全部 collecting 轮整轮 DTO（安卓免二次拉取）；实时段只收 questionnaire_updated 事件，按 payload.roundId 重查轮次 → assemble_round 整轮 DTO 发送（SSE payload 富化走 gateway 重查而非 NOTIFY 加大，数据真源在库）；轮次按当前状态原样发，安卓以 status 判断；重连补发 collecting 快照 |
| /api/mobile/projects/{id}/interview/report | POST | 移动端访谈片段上行（ADR-018）：segments 非空，单段 text 非空且 ≤20000 字符、0 ≤ startSec < endSec、时长 ≤180 秒（防误传整场录音，超限 400 拆段）；项目必须 mode=interview（400 提示走 meeting/transcript）、不存在 404；seq=项目内 max+1（transcript/interview 共用分配助手）；片段落库（content=分段文本拼接、start/end 取首尾、segments 存原始 JSON）→ 渲染为用户消息直通落库（【访谈片段 seq=N】[fragment:id] 前缀，gateway 按当前 speaker_map 渲染）→ 入队 Start（非 Summarize，ADR-018 对 ADR-017 模式内偏离：溯源要求原文进上下文，payload {content, batch, fragmentId}）；返回 202 InterviewReportAck |
| /api/mobile/projects/{id}/interview/recording | POST | 移动端录音 chunk 落盘（ADR-018 决策 3，body 为音频字节）：query {seq（≥1）, startSec, endSec}；startSec < endSec 且时长 ≤120 秒 400、body ≤8MB 413；项目必须 interview 模式；落盘经 WorkspaceFs recordings/{seq:03}.webm，manifest 行 (project_id, seq) 唯一——同 seq 重传覆盖文件与行（幂等，不做断点续传协议）；返回 202 RecordingChunkAck |
| /api/mobile/projects/{id}/interview/questions | GET | 题卡历史（ADR-018 决策 5 单通道修订 2026-12-14，GET 单真源）：数据源 = interview_question_cards 表全量（**不过滤 message_id**——孤儿卡 = 出卡写表成功但 run 中断未回填，是活卡必须可见），Id 倒序分页；query after=**cardId 游标**（Id 严格小于）、limit 缺省 20 上限 100；返回 QuestionCardDto 数组（含跨 run 全部卡含已答卡），answered/answerSummary 为表行真实状态 |
| /api/mobile/projects/{id}/stream/questions | GET | 移动端题卡信号 SSE（ADR-018 决策 5 单通道修订 2026-12-14）：**回放段为空**；实时段只监听 question_cards_changed 信号，原样转发空 payload 事件（data 固定 "{}"，零 DB 查询不经富化）；客户端收到信号或重连成功后重拉 GET /interview/questions 重建视图（数据唯一真源是 GET 历史；信号允许丢，SSE onopen 重拉兜底） |
| /api/mobile 路由组 | — | 统一前置 require_api_token 中间件：`Authorization: Bearer <token>` 与 [gateway] api-token 常量时间比较；未配置 token → 503 全部拒绝（忘配即禁用，绝不裸奔）；缺失/不匹配 → 401；现有 /api 路由不受该中间件约束 |
| /api/projects/{id}/interview/questions | GET | 题卡历史 web 侧挂载（ADR-018）：与 /api/mobile/projects/{id}/interview/questions 同 handler 同语义（前端同源免 token 访问，鉴权口径与其余 /api 端点一致）；安卓仍走 mobile 路由 |
| /api/projects/{id}/stream/questions | GET | 题卡专用 SSE web 侧挂载（ADR-018）：与 /api/mobile/projects/{id}/stream/questions 同 handler 同语义；前端「访谈」页签（右侧面板首页签，interview 模式）消费 |
| /api/llm/providers | GET | provider 列表（createdAt 升序；apiKeySet 脱敏布尔） |
| /api/llm/providers | POST | 登记 provider（name 必填，重名 409；apiKey 与 apiKeyEnv 二选一，env 优先；adapter 为 genai 预设枚举，非法值 422；仅 openai/anthropic/ollama 必填 baseUrl，缺失 400，其余预设可留空走 genai 默认 endpoint）；返回 201 |
| /api/llm/providers/{name} | DELETE | 删除 provider（事务级联删其 models）；404 / 204 |
| /api/llm/models | GET | model 列表（含 provider 逻辑名联查） |
| /api/llm/models | POST | 登记 model（provider 为逻辑名，未登记 400；重名 409；isDefault 置真时清零其他默认）；返回 201 |
| /api/llm/models/{name} | DELETE | 删除 model；404 / 204 |
| /api/llm/providers/{name} | PUT | 编辑 provider（name 不可改；apiKey/apiKeyEnv 缺省保持、空串清除、非空更新；adapter 规则与登记一致）；200 / 400 / 404 |
| /api/llm/models/{name} | PUT | 编辑 model（改名 / 换 provider / 设默认，改名冲突 409）；200 / 400 / 404 / 409 |
| /api/llm/probe-models | POST | 探测 provider 可用模型：key 来源 apiKeyEnv 环境变量 > apiKey 明文 > provider 库内 key；endpoint 来源 baseUrl > 内置预设映射（不在映射且未填 baseUrl 400）；OpenAI 兼容 /models、anthropic /v1/models、ollama /api/tags；返回去重排序模型 id 列表；200 / 400 / 502 |

## LLM 适配器枚举（llm_providers.adapter，与 genai 0.6 AdapterKind 预设对齐）

- 取值（lower-str）：`openai` `openai_resp` `gemini` `anthropic` `fireworks` `together` `groq` `aihubmix` `mimo` `moonshot` `nebius` `xai` `deepseek` `zai` `bigmodel` `aliyun` `baidu` `cohere` `ollama` `ollama_cloud` `vertex` `github_copilot` `opencode_go` `bedrock_api` `open_router` `minimax`
- `openai` / `anthropic` / `ollama` 为通用协议适配器：登记必填 baseUrl（前端与后端双重校验）；其余预设 baseUrl 可留空，运行期走 genai 预设默认 endpoint
- `zai` 预设：模型名带 `zai_coding::` 前缀（如 `zai_coding::glm-4.6`）由 genai 自动路由到智谱 coding plan endpoint
- 运行期解析（agent LlmResolver）：DB adapter 列 → 枚举 → genai AdapterKind；不在预设内的值直接报错，不再静默

## chat 判定规则

| 场景 | 行为 |
|------|------|
| 无 run 或 run 非 waiting | Start job；用户消息 batch=最新 run.batch+1（无 run 则 1）、turn=None、run_id=None（run 行由 worker 创建后按 batch 回填）；payload {content, batch, provider?, model?} |
| run waiting | Resume job，纯文本走"忽略续跑"通道：decisions 全部置空（不充当答卷，问卷轮保持 collecting）+ payload deferredInput=content（worker 注入"用户暂时忽略了本轮提问 + 新输入"的 tool_result 续跑）；batch 收口时若问卷轮仍 collecting → run 自动重回 waiting（原挂起调用恢复），补答经 POST /questionnaires/{roundId}/submit 的 decisions Resume 注入。结构化答卷统一走 submit 接口 |
| 项目不存在 | 404 |
| content 为空 | 400 |

## 问卷（ADR-009 独立存库 + ADR-010 独立生命周期）

| 端点 | 行为 |
|------|------|
| GET /api/projects/{id}/questionnaires | 轮次列表（created_at 降序）+ 各轮 items（sort_order 升序）+ progress（answered = answered+skipped，现算不落库）；最新 run waiting 但无 collecting 轮时结构化 warn 兜底 |
| GET /api/projects/{id}/questionnaires/{roundId} | 单轮详情（含 items + progress）；404：项目或轮次不存在（轮次跨项目不可见） |
| POST /api/projects/{id}/questionnaires/{roundId}/submit | 答卷提交（条目级，ADR-017）：校验链（1 项目存在 2 轮次存在且属项目 404 → 3 状态 collecting 409 → 4 answers 非空 / question_key 无重复 / keys ⊆ 轮内 keys（缺失不再要求=允许部分提交，多余 key 400）→ 5 非 skip 答案非空白 400 → 6 已终态条目出现于提交集 400（一次闭合永久生效，禁止覆盖））→ 下标直映射（ADR-016 决策 3 单一收口点：display_options 精确命中 → 落原版 options[i] 专业答案；逃生选项/自由输入/旧轮无 display_options → 原话透传；多选按「、」拆分逐片段映射后重组；display_answer 存用户提交原文）→ 构造 ItemClosure 委托 questionnaire_domain::close_items（shared 单一写入口，事务内闭合条目 + 全部条目终态自动 round=submitted；skip → status=skipped/answer=None/来源 user）→ roundClosed 时启停联动入队（202）：最新 run waiting 且轮次 toolUseIds ⊆ suspendedCalls → decisions Resume（decisions 口径不变：整轮全部条目——此刻全轮终态；G6 fail-fast）；否则（无 run / 已收口 / 挂起集变化）→ 延续 run Start（batch=最新 run.batch+1，问卷结论构造为用户输入落库——对话投影真源仍是问卷表）；roundClosed=false 仅 NOTIFY（202 但 jobId=0/jobKind=none，无联动）；入队失败补偿：round 回退 collecting + 本批闭合条目回退 unanswered（先前批次闭合保持，前端可重新提交本批）。定稿确认卷（round.purpose=baseline_seal）：提交恒 202 受理，闭合由模型在联动 run 内调用 baseline_seal 工具执行（提交路径无 seal 判定分支） |

## SSE 事件（GET /stream）

| 事件 | 行为描述 |
|------|---------|
| chat_message | 历史回放：连接后先推送消息表全量（带 id 作为 Event-ID） |
| run_status | 回放最新 run 状态（runId/status/batch/turn/state） |
| run_started | worker NOTIFY：run 启动（runId/batch） |
| agent_delta | 流式文本增量（句末标点或 120 字符节流聚合） |
| agent_suspended | HITL 挂起（payload = suspendedCalls 数组） |
| run_finished | run 收口（status: completed / budget_exhausted + summary） |
| run_failed | run 失败（error）；含 runner 二次核对 fail-fast（decisions 与挂起调用不一致/为空 → "答卷决策不完整"）。原始报错落库 run.summary：run_status 回放（含重连补发）status=failed 时带 error 字段，前端刷新后可还原并一键复制 |
| questionnaire_updated | 问卷变更（ADR-009）：payload {roundId, status, progress:{answered,total}}；出卷 0/N、提交 N/N、取代/作废均 NOTIFY |
| baseline_sealed | 基线定稿（ADR-011/015 修订）：payload {baselineId, versionNo, sealedAt}；由 baseline_domain::seal_baseline 内聚 NOTIFY（唯一触发路径：模型 baseline_seal 工具——定稿唯一收口 = 对话管线，ADR-019 决策 1 修订），前端即时感知"周期已定格" |
| artifact_updated | 产物登记/覆盖（ADR-012）：payload {artifactId, artifactType, typeLabel, baselineId, versionNo, fileName, relativePath, updatedAt, action: "registered"\|"overwritten"}；登记成功后由 artifact_domain 内聚 NOTIFY（gateway 不重复发）；action=registered 驱动对话提示卡，overwritten 静默刷新列表（覆盖是正常动作，不重复打扰） |
| requirement_updated | 需求条目变更（ADR-004 修订用户动作）：payload {requirementId, originId, status, version, baselineId}；用户 confirm/rollback/retire 成功后 NOTIFY（best-effort，生效优先），驱动看板三列即时刷新与对话页确认引导卡 |
| audit_completed | 完整性审计完成（ADR-015）：payload {auditId, closedCount, gapCount, gate: "all_closed"\|"open_gaps"\|"no_audit"}；batch 收口审计落库后由 worker NOTIFY，前端即时感知系统完整度画像更新 |
| seal_blocked | 基线定稿阻断（确认权在人）：seal 事务守卫拒绝 UnconfirmedItems 时 NOTIFY，payload {unconfirmedCount}；唯一触发路径：模型 baseline_seal 工具（定稿唯一收口 = 对话管线，ADR-019 决策 1 修订）；前端渲染"前往需求管理确认需求"紫色提示卡（对话页跳看板；看板页就地确认），模型侧只收固定等待指令；审计 OpenGaps 是覆盖面问题，走缺口清单引导补条目/发问卷，不触发本事件 |
| question_cards_changed | 题卡变化信号（ADR-018 决策 5 单通道修订 2026-12-14）：**无 payload**——出卡落库回填（LoopEngine）/ 出卡工具 / interview_answer 闭合三处统一 NOTIFY；/stream/questions 原样转发，客户端收到后重拉 GET interview/questions（数据一律 GET 单真源）；信号允许丢，SSE 重连 onopen 重拉兜底（旧 question_card_updated 整卡推送语义废弃） |
| Last-Event-ID | 断线重连按消息 id 补拉 chat_message，不重复 |

## DTO（shared/schema/api.rs，serde camelCase）

| DTO | 用途 |
|-----|------|
| ProjectOut | 项目（id/name/description/mode（questionnaire/interview，ADR-018）/createdAt/updatedAt） |
| ProjectUpdateIn | 项目编辑（name/description，camelCase） |
| ChatIn / ChatAck / ChatOut | 发消息入参（content 必填；provider/model 可选按名指定会话 LLM；ADR-009 后无 answers 字段，答卷走问卷 submit 接口）/ 202 应答（projectId/jobId/jobKind）/ 消息 |
| QuestionnaireRoundOut / QuestionnaireItemOut / QuestionnaireProgressOut | 问卷读侧 DTO（progress 现算：answered = answered+skipped；QuestionnaireItemOut 含 displayQuestion/displayOptions/displayAnswer 人话版三字段 + answerSource 答案来源（user/meeting，ADR-017 决策 3——模型代答与用户答案可区分；None=旧数据），ADR-016——缺省（旧轮/翻译回退轮）前端 fallback 原版字段） |
| SubmitAnswersIn / SubmitAck | 答卷提交入参（answers[{questionKey, answer, skip}] + 可选 text 附言落 items.answer_text + provider/model 透传）/ 202 应答（roundId/jobId/jobKind（resume/start/none）/roundClosed——条目级语义：false=部分提交未收口（jobId=0/jobKind=none 无联动），true=全终态自动收口并联动）；入参契约不变：前端提交它看到的文本（人话版），人话 → 专业答案的下标直映射是服务端内部行为（ADR-016 决策 3），answer 列落专业版、display_answer 落用户原文 |
| MeetingTranscriptIn / MeetingTranscriptAck | 移动端片段上行入参（content 必填）/ 202 应答（fragmentId/jobId/seq） |
| RequirementOut / RequirementDetail / RequirementSourceOut / ClarificationOut | 需求看板与详情（RequirementOut 含 baselineId/originId，ADR-011；RequirementSourceOut 含 fragment 定位三要素 FragmentRefDto，kind=fragment 时填充，ADR-018） |
| RequirementActionIn | 用户条目动作入参（rationale 可选，retire 必填语义在领域侧校验） |
| BaselineOut / BaselineItemOut | 基线（id/projectId/versionNo/status/snapshot/diffFrom/items/pendingCount/createdAt）与变更登记明细（id/requirementId/operation/rationale/beforeVersion/createdAt） |
| ArtifactOut | 产物（id/baselineId/baselineVersionNo 联查/artifactType/typeLabel/fileName/relativePath/createdAt/updatedAt，ADR-012） |
| LlmProviderIn / LlmProviderOut | provider 登记（apiKey/apiKeyEnv 二选一）/ 出参（apiKey 脱敏为 apiKeySet） |
| LlmModelIn / LlmModelOut | model 登记（provider 逻辑名，isDefault 可选）/ 出参（含联查 provider 名） |
| AuditDto / DimensionAuditDto / GapDto | 完整性审计记录（id/baselineId/batch/turn/closedCount/dimensions 结构化七维/summary/status/createdAt）/ 单维判定（key/name 中文名服务端映射/status/evidenceIds/gaps）/ 缺口（id/dimension/description/suggestion/status/closeNote，行级数据供窗口②驳回定位）；009 audits 接口消费 |
| CloseGapIn | 窗口②驳回闭合入参（note 必填非空） |
| InterviewSegmentIn / InterviewReportIn / InterviewReportAck | 访谈上报（ADR-018）：分段（speaker/startSec/endSec/text）/ 入参（segments 非空）/ 202 应答（fragmentId/seq/jobId） |
| RecordingChunkAck | 录音 chunk 上行应答（seq/startSec/endSec） |
| QuestionCardDto | 访谈题卡（messageId/status: ask\|listen\|wrap_up/answered 读侧推导=不在最新非空队列快照/main/followUps≤2/createdAt；SSE 推送与 GET 历史共用组装点 card_to_dto——SSE 侧恒 false，GET 侧经 mark_answered 打标） |
