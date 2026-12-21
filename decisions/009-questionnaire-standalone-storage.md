# ADR-009：问答独立存库为问卷（轮次 + 题目），答卷独立接口，与聊天消息机制解耦

- 状态：Accepted（生命周期绑定语义已被 ADR-010 部分取代）
- 日期：2026-12-03
- 调研与方案细节：`docs/research/2026-12-03-问卷问答独立存库-讨论稿.md`（已定稿）
- Amended by: 010-questionnaire-independent-lifecycle（run 收口作废 / supersede / waiting-only 答卷联动不再适用）

## 背景与问题

Agent 澄清问答目前无独立持久化：问题只存活在 `agent_runs.state.suspendedCalls`（工具参数）里，run 结束即成"化石"；用户答复混在 `POST /chat` 的 `answers` 字段中，落库为 chat_message 的 `answer` 块，与聊天消息混存。由此带来四个问题：

1. 问答无法完整溯源（部分作答、中途放弃等状态丢失），需求溯源链断裂——问卷问答是 FDE 需求结构化的关键一级依据，必须全量保留
2. 答卷与聊天共用一个接口，语义混乱，无法校验"是否答完所有问题"
3. 前端问答卡片渲染依赖消息块的隐式约定，右侧「问卷」页签（ADR-008 已占位）无数据源支撑
4. 既有 `clarifications` 表（挂在 requirement 下）在 ask_user 流程中完全未使用，形同虚设

## 决策

问答独立成机制，与聊天消息彻底解耦：

- **存库**：新增 `questionnaire_rounds`（轮次）+ `questionnaire_items`（题目）两表，全量保留问答（问题、答案、状态、轮次），作为需求溯源一级依据。worker 在 run 挂起时出卷落库，run 收口作废未完成轮次（不删数据）
- **答卷独立接口**：`POST /api/projects/{pid}/questionnaires/{round_id}/submit`，gateway 校验完整性（是否答完所有问题），校验通过后事务内写答案并自动入队 Resume 拉起 Agent；消息表不写任何行
- **SSE**：新增 `questionnaire_updated` 事件（含进度 answered/total），问卷有独立查询接口（`GET /questionnaires`），前端「问卷」页签全量拉取 + 事件增量刷新
- **答案零丢失（最高约束）**：任何已提交的用户回答必须进入 LLM 上下文（decisions → tool_result 注入），不得因改造被忽略或丢失；decisions 为空拒绝入队（fail-fast），worker 入 run 前二次核对
- **LLM 上下文组成不变**（checkpoint 消息 + tool_result 注入），只把持久化真源从消息块换为问卷表

### 开放问题决议（Q1–Q7）

| # | 问题 | 决议 |
|---|------|------|
| Q1 | clarifications 表归宿 | 废弃合并：冻结不再写入，需求详情 `clarifications` 段改从问卷表聚合 |
| Q2 | POST /chat answers 旧路径 | 直接移除，前端同迭代改造，不保留双轨 |
| Q3 | 新 run 是否注入历史问卷摘要、避免 Agent 重复提问 | **v1 就做**：新一轮 Start 时将历史问卷结论压缩注入上下文（用户明确要求，防止重复提问浪费 HITL 轮次） |
| Q4 | 答完所有问题的校验口径 | 允许显式 skipped，tool_result 注入"（用户跳过）"表述 |
| Q5 | 历史数据回填 | 不回填（项目早期数据量小，溯源价值低） |
| Q6 | 聊天流占位消息 | 保留一条轻量占位（"Agent 已发起问卷 → 问卷页签"），纯展示不含答案数据，作时间轴锚点 |
| Q7 | 轮次是否挂 requirement_id | v1 不挂，溯源经 requirement_sources 反向引用（source 类型 `questionnaire_item`） |

### 备选方案对比

| 方案 | 结论 |
|------|------|
| 独立问卷双表（选定） | 轮次/题目结构完整承载状态机与溯源，查询直查，与消息解耦干净 |
| 沿用 run.state + 消息 answer 块（现状） | 零迁移成本，但溯源靠解析 JSON、状态丢失、答卷无法独立校验，长期脆弱 |
| 单表（题目表不设轮次） | 少一张表，但进度（0/7）、summary、superseded 等轮次语义无处安放，Resume decisions 生成要靠分组反推 |
| 保留 clarifications 双轨并存 | 迁移量小，但两套问答存储长期维护成本高，真源分裂 |

## 理由

1. 问答是需求溯源的一级依据，值得独立建模而非寄生在消息块和 run.state JSON 里——"消息是流式过程，问卷是结论资产"，两者生命周期与访问模式完全不同
2. 答卷独立接口才能实现"答完所有问题才拉起 Agent"的产品语义，混在 chat 里只能靠调用方自觉
3. 用户答复不进消息表后，聊天流与问卷页签各自单一真源，前端不再依赖 answer 块解析的隐式约定
4. Q3 注入历史问卷摘要：Agent 重复提问直接消耗 HITL 轮次与用户耐心，v1 就做收益大于成本（实现仅一段压缩上下文注入）
5. fail-fast + 双重核对把"答案落库但 Agent 没收到"这类静默丢失在链路上堵死——大模型丢失关键用户回答信息属于最高级缺陷

## 正面后果

- 问答全量可溯源：requirement_sources 可引用 questionnaire_item，需求条目到问答的证据链闭合
- 问卷页签有独立数据源（GET + SSE），前端呈现与数据机制解耦
- 答卷完整性校验后自动拉起 Agent，HITL 交互更顺

## 负面后果与缓解

- 新增两张表与一条 SSE 事件，迁移面扩大 → 三步切分（P1 写侧落库 → P2 答卷闭环 → P3 旧路径清理），每步可独立验证
- 移除 POST /chat answers 是破坏性接口变更 → 前端同迭代改造；P3 删除前必须 E2E 验证新链路答案注入生效
- 新旧机制过渡期双真源并存（P1–P2 期间）→ 旧路径只在 P2 验证通过后（P3）移除，窗口期可控
- 历史问答无问卷记录（不回填）→ 旧数据仍可经 run.state 与消息块追溯，接受降级

## 修订记录

| 日期 | 变更 |
|------|------|
| 2026-12-03 | 初次建档（定稿自 docs/research 讨论稿，Q3 由"v1 不做"改为"v1 就做"） |
| 2026-12-03 | 计划落地（docs/plans/003 P1–P3 全量实施）：出卷幂等键取 run_id+tool_use_ids 集合；G6 二次核对在 runner Resume 分支 fail-fast；入队失败补偿回退 collecting；summary 摘要 4000 字符截断常量化（SUMMARY_MAX_CHARS） |
| 2026-12-03 | 生命周期绑定语义（run 收口作废未提交轮 / 同 run 新卷取代旧卷 / 答卷仅 waiting 可联动）由 ADR-010 取代：问卷独立生命周期，经"上下文注入 + 会话启停"双桥梁与对话机制联动 |
