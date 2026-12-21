# 步骤 8：契约同步与全量验证

> 文件：`spec/api-contract.md` · `spec/database-contract.md` · `spec/agent-contract.md` · `ARCHITECTURE.md` · 部署配置文档（config.toml 注释 / .env.example）
> 依赖：步骤 01–07 全部完成

---

## 目标

行为契约三件套随代码落地同步更新；ARCHITECTURE.md 与配置三处同步（coding-rule §5）；全量验证通过。

---

## 核定义：契约更新清单

### spec/api-contract.md

- 新增三个移动端点：`POST /api/mobile/projects/{id}/meeting/transcript`（202 + MeetingTranscriptAck）、`GET /api/mobile/projects/{id}/stream/questionnaires`（SSE，事件 questionnaire_updated 整轮 DTO 含 items）、`POST /api/mobile/projects/{id}/questionnaires/{round_id}/submit`（与既有 submit 同契约 + 静态 token）
- `Authorization: Bearer <token>` 头说明；未配置 token 时移动端点 503
- 既有 `POST .../questionnaires/{round_id}/submit` 语义修订：允许部分条目（缺失不报错、多余仍 400）；已终态条目出现在提交集 → 400；响应增 `roundClosed`
- `QuestionnaireItemOut` 增 `answerSource`

### spec/database-contract.md

- 新表 `meeting_fragments`（列清单 + 索引）
- `questionnaire_items.answer_source`（NULL / user / meeting）
- `agent_run_jobs.kind` 值域增 `summarize`（payload {fragmentId}）

### spec/agent-contract.md

- 新工具 `questionnaire_answer`（schema + 语义：仅 unanswered 可闭合、答案须来自输入、不可撤销）
- run Start 上下文组成变更：digest = 已提交轮摘要 + collecting 轮未闭合条目摘要（提示词指引工具用法）
- JobKind::Summarize 执行语义（纪要总结失败回退原文，不 fail run）

### ARCHITECTURE.md

- 模块清单/文件布局：agent 增 summarizer + questionnaire_answer；gateway 增 api/meeting、auth、mobile 路由组；shared 增 questionnaire_domain、models/meeting_fragment
- 依赖方向不变（无新增跨模块依赖，确认即可）

### 配置三处同步

- `shared/config.rs`（步骤 01 已做）
- 部署配置文档：config.toml 增 `[gateway] api-token`、`[llm] summarizer-model` 示例与说明
- ARCHITECTURE.md（如上）

---

## 验证清单（全量）

```bash
cargo check          # 编译零错误
cargo test           # 全量测试（含本计划新增测试）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py   # 自检全过
```

新增测试归口（随各步骤落地，此处汇总验收口径）：

| 测试文件 | 覆盖点 |
|----------|--------|
| `test/shared/questionnaire_domain.rs` | close_items：部分闭合、终态拒绝、全终态自动收口、skip 语义、来源标记 |
| `test/worker/queue_serialization.rs` | claim 同项目互斥、跨项目不受影响、reclaim 解除互斥 |
| `test/agent/summarizer_flow.rs` | summarize_fragment：正常输出、校验失败重试耗尽回退 None、模型解析失败回退 |
| `test/agent/questionnaire_answer_tool.rs` | 工具闭合：unanswered 闭合、终态拒绝、round 自动收口、来源=meeting |
| `test/gateway/meeting_api.rs` | 片段上行：落库、seq 递增、入队 Summarize、超长 400、token 401/503 |
| `test/gateway/questionnaire_partial_submit.rs` | 条目级提交：部分提交不联动、整轮闭合联动（Resume/延续 run 双桥梁）、roundClosed 字段、终态条目 400 |

人工验收项（前端不入自检，用户人肉）：

- 安卓链路端到端：上行片段 → SSE 收到问卷整轮结构 → 条目级提交 → 会话推进
- 串行观察：片段密集上行时 run 依次执行不并行
- 前端回归：整卷提交、问卷页签、SSE 均不受影响
