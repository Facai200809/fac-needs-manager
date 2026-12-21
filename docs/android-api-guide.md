# FDE 需求管理 · 安卓端 API 接入指南

> 面向安卓云会议管线的移动端点组（`/api/mobile`）+ 问卷条目级提交 + 访谈模式（ADR-018）。
> 全部字段 JSON camelCase；ID 为 53 位以内雪花 ID（安卓 `long` 可安全承载，勿用 int）；时间戳毫秒。

## 1. 接入基础

- **Base URL**：`http://<服务器>:8080`（前端 vite 5173 的 `/api` 也反代到网关，安卓直连网关端口）
- **鉴权**：`/api/mobile` 全部端点要求请求头
  ```
  Authorization: Bearer <token>
  ```
  token 由后端在 `config.toml [gateway] api-token` 配置。行为约定：
  - **未配置 token → 全部端点 503**（忘配即禁用，不会裸奔上线）
  - 缺失/错误 → **401**
  - 现有 Web 前端 API（`/api/...`）不受此中间件约束
- **内容类型**：`Content-Type: application/json`（除注明 multipart 外）

## 2. 端点清单

| # | 端点 | 方法 | 用途 |
|---|------|------|------|
| 0 | `/api/projects` | POST (multipart) | 创建项目（会议管线的入口：拿到 projectId 才能上行/收卷；公共端点，无需 token；`mode` 字段选管线，见 2.0） |
| 0.5 | `/api/mobile/projects` | GET | 项目列表（未删除项目，createdAt 降序；需 token，安卓选项目用） |
| 1 | `/api/mobile/projects/{id}/meeting/transcript` | POST | 会议 ASR 转写片段上行，后台自动总结并入对话（questionnaire 模式） |
| 2 | `/api/mobile/projects/{id}/stream/questionnaires` | GET (SSE) | 问卷专用实时流，收整轮问卷 DTO |
| 3 | `/api/mobile/projects/{id}/questionnaires/{roundId}/submit` | POST | 问卷条目级提交（支持分批提交） |
| 4 | `/api/mobile/projects/{id}/interview/report` | POST | 访谈片段上行（interview 模式，直通 Agent run） |
| 5 | `/api/mobile/projects/{id}/interview/recording` | POST | 录音 chunk 落盘（interview 模式，body 为音频字节） |
| 6 | `/api/mobile/projects/{id}/interview/questions` | GET | 题卡历史倒序分页 |
| 7 | `/api/mobile/projects/{id}/stream/questions` | GET (SSE) | 题卡专用实时流，收题卡 DTO |

---

### 2.0 创建项目

```
POST /api/projects        （multipart/form-data，公共端点，无需 token）
字段：
  name         必填非空，去首尾空白
  description  可选
  mode         可选，questionnaire（默认，问卷收集管线）/ interview（现场访谈管线，ADR-018）
  attachments  可选，可重复多个文件字段（落项目 workspace uploads/，作为模型可解析的材料）
```

**201 应答**：
```json
{"id": 6819..., "name": "xx项目", "description": "", "mode": "interview", "createdAt": 1765..., "updatedAt": 1765...}
```

`id` 即后续所有 `/api/mobile/projects/{id}/...` 调用的项目标识。两种模式端点严格分流：
questionnaire 项目打访谈端点 / interview 项目打 transcript 端点都会 400。

**错误**：400 name 为空 / multipart 格式错；500 内部（含附件保存失败）。

```bash
curl -X POST http://127.0.0.1:8080/api/projects \
  -F "name=华东客户数字化项目" \
  -F "attachments=@/path/会议材料.xlsx"
```

---

### 2.0b 项目列表

```
GET /api/mobile/projects
Authorization: Bearer <token>
```

**200 应答**：`ProjectOut` 数组（与创建项目应答同结构），未删除项目，`createdAt` 降序：
```json
[{"id": 6819..., "name": "xx项目", "description": "", "createdAt": 1765..., "updatedAt": 1765...}]
```

### 2.1 片段上行

```
POST /api/mobile/projects/{id}/meeting/transcript
{"content": "<ASR 转写原文片段>"}
```

- `content` 必填非空；上限 **20000 字符**（超限 400，请客户端自行拆段）
- 后台行为：片段落库 → worker 独立上下文总结成纪要小节 → 纪要追加进 `meeting-minutes.md` → 自动构造用户消息拉起 Agent run（模型会基于片段推进对话，需要澄清时经 ask_user 出问卷）

**202 应答**（已受理，总结异步进行）：
```json
{"fragmentId": 6819..., "jobId": 6820..., "seq": 3}
```
`seq` 为项目内片段序号（1 起，严格递增），可用于断点续传判断：重试上行前可按 `seq` 去重。

**错误**：400 内容为空/超长；404 项目不存在；401/503 鉴权；500 内部。

```bash
curl -X POST http://127.0.0.1:8080/api/mobile/projects/123/meeting/transcript \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"content": "客户说报表要支持导出 Excel，月度对账单必须准确"}'
```

### 2.2 问卷专用 SSE

```
GET /api/mobile/projects/{id}/stream/questionnaires
Authorization: Bearer <token>
```

- 响应 `Content-Type: text/event-stream`，keep-alive ping 每 15 秒
- **事件唯一**：`questionnaire_updated`，data = **整轮问卷 DTO**（含全部题目与进度，无需二次拉取）
- 连接建立即回放该项目全部 `collecting`（收集中）轮次；断线重连后同样补发 collecting 快照——**重连即自愈，客户端无需本地缓存对账**
- 轮次按当前状态原样推送，客户端以 `status` 判断（`collecting`=待作答 / `submitted`=已收口）

DTO 结构：
```json
{
  "id": 6830..., "runId": 6821..., "batch": 4, "turn": 2,
  "summary": "关于报表导出的三个澄清问题",
  "status": "collecting",
  "progress": {"answered": 1, "total": 3},
  "items": [{
    "id": 6831..., "questionKey": "0", "sortOrder": 0,
    "question": "导出格式是什么？",
    "options": ["Excel", "PDF", "两者都要"], "multiSelect": false,
    "answer": null, "answerText": null,
    "displayQuestion": "导出成什么格式？", "displayOptions": ["Excel 表格", "PDF 文件", "两种都要"],
    "displayAnswer": null, "answerSource": null,
    "status": "answered", "createdAt": 1765..., "answeredAt": null
  }],
  "createdAt": 1765..., "submittedAt": null
}
```

关键字段：
- `displayQuestion` / `displayOptions`：人话版题面/选项（给用户看的），`null` 时回退 `question` / `options`；**提交时 `questionKey` 必须用原版 `questionKey`，答案文本按 `displayOptions` 的人话选项提交**
- `answerSource`：`user`=用户提交 / `meeting`=模型从会议内容代答（安卓 UI 可标注"已从会议内容确认"）/ `null`=旧数据
- `progress.answered` 口径含 `skipped`

### 2.3 答卷提交（条目级）

```
POST /api/mobile/projects/{id}/questionnaires/{roundId}/submit
{
  "answers": [
    {"questionKey": "0", "answer": "Excel 表格"},
    {"questionKey": "2", "answer": "", "skip": true}
  ],
  "text": "另外预算这周给不了"        // 可选附言
}
```

- **允许部分提交**：不必一次答完所有题，缺题合法；提交多次累加
- **一次闭合永久生效**：已答过的条目不可再次提交（覆盖会被 400 拒绝）
- 当轮**全部**条目终态时轮次自动收口（`roundClosed=true`），此刻才触发对话联动

**202 应答**：
```json
{"roundId": 6830..., "jobId": 6835..., "jobKind": "start", "roundClosed": true}
```
- `jobKind`：`resume`/`start`（联动已触发）/ `none`（部分提交未收口，`jobId`=0）
- `roundClosed=false` 时正常情况：继续收 SSE 等模型后续动作

**错误**：
| 状态码 | 场景 |
|--------|------|
| 400 | answers 空 / questionKey 重复 / 含轮内不存在的 key / 非 skip 空白答案 / 提交集含已终态条目（报文附 key 清单） |
| 404 | 项目或轮次不存在 |
| 409 | 轮次非 collecting（已收口后再提交） |
| 500 | 入队失败（轮次自动回退 collecting，可重试提交） |

---

## 3. 推荐业务流程

```
创建项目(2.0，拿 projectId) ──► 会议中持续上行片段(2.1)
                                   │ 后台总结+自动开 run 提问
                                   ▼
        安卓 SSE 收 questionnaire_updated (2.2, status=collecting)
                                   │ 用户逐题作答，可分批
                                   ▼
        POST submit (2.3) ──► roundClosed=false：继续等新题目
                              roundClosed=true ：本轮结束，
                              Agent 基于答案继续产出需求/基线
```

- 每片段独立驱动一轮对话，安卓只需管好"上行 + 收问卷 + 提交"三个动作
- 模型可能从会议内容直接代答部分条目（`answerSource=meeting`），这些条目不要再提交
- 答案是"专业版→人话版"服务端内部映射的：前端提交它看到的文本（人话选项/自由输入），无需关心落库格式

---

## 5. 访谈模式（ADR-018，mode="interview" 项目专用）

与问卷模式的关键差异：**没有问卷轮**——Agent 每轮产出一张"提词卡"（给客户经理照读的问题），
客户回答以带说话人标签的转写片段回传，直接驱动下一轮 run。信息实时沉淀为需求条目
（条目来源 kind=fragment，web 端详情抽屉可跳录音复核），收口阶段（一级交付/基线）由后台完成，
安卓端全程无感知。

### 5.1 访谈片段上行

```
POST /api/mobile/projects/{id}/interview/report
{
  "segments": [
    {"speaker": "用户A", "startSec": 0,  "endSec": 15, "text": "这个系统的月产量数据是由谁统计的呢？"},
    {"speaker": "用户B", "startSec": 16, "endSec": 40, "text": "生产部每天记录，月底汇总给厂长"}
  ]
}
```

- `segments` 非空；单段 `text` 非空且 ≤20000 字符；`0 ≤ startSec < endSec` 且单段时长 ≤**180 秒**
  （超限 400，按 60s 节奏拆段上行）
- `speaker` 用 ASR 原样标签（如"用户A"）。首片段之后系统会自动校准角色映射：
  与 FDE 照读问题模糊匹配成功的说话人自动识别为"客户经理(FDE)"，其余识别为客户——
  客户端无需也不应自行猜测角色
- 后台行为：片段落库（时间轴与原始分段全量保留）→ 渲染为用户消息直通 Agent run
  （不走纪要总结——溯源要求原文进上下文，"条目↔片段↔录音"对齐）

**202 应答**：
```json
{"fragmentId": 6819..., "seq": 3, "jobId": 6820...}
```

**错误**：400 空 segments/时间轴非法/超时长；400 项目非 interview 模式；404 项目不存在。

### 5.2 录音 chunk 落盘

```
POST /api/mobile/projects/{id}/interview/recording?seq=1&startSec=0&endSec=60
Authorization: Bearer <token>
Content-Type: application/octet-stream

<音频字节（webm）>
```

- **60s 定长切分**，按顺序上行；单 chunk ≤**120 秒**（400）、≤**8MB**（413）
- **seq 幂等**：同 seq 重传直接覆盖文件与 manifest 行，重复上传不报错不重复——
  网络抖动场景放心重试；不做断点续传协议
- 落盘路径 `recordings/{seq:03}.webm`，与片段时间轴（startSec/endSec）一起支撑
  web 端"条目 → 片段 → 录音跳转"复核链路

**202 应答**：
```json
{"seq": 1, "startSec": 0, "endSec": 60}
```

### 5.3 待问队列（单通道：GET 单真源 + 信号重拉，2026-12-14 修订）

```
GET /api/mobile/projects/{id}/stream/questions
Authorization: Bearer <token>
```

- **事件唯一**：`question_cards_changed`，data 固定 `"{}"`（**无 payload 信号**，
  不携带任何卡数据）——出卡 / 闭合共用同一信号
- **队列视图 = 客户端本地过滤**（数据唯一真源是 5.4 历史 GET）：
  1. `GET interview/questions?limit=100` 拉取题卡全量
  2. 队列 = 过滤 `status=ask && answered=false` 的卡（按 cardId 升序）+
     最近一张 `status=wrap_up` 卡（软信号不因重连丢失）
  3. 收到信号或 SSE 重连成功（onopen）即**重拉 GET 重建队列视图**——
     闭合卡自动移出队列，禁止按单卡追加/移除渲染
- **闭合语义**：agent 消化答案后闭合题卡（status=answered + answerSummary 落库）
  → 服务端 NOTIFY 信号 → 端重拉 GET → 闭合卡从队列消失
- **孤儿卡**：messageId 未回填（=0）的 ask 卡是活卡，必须出现在队列
  （出卡写表成功但 run 中断未回填的场景，2026-12-14 修订后历史 GET 可见）
- SSE 仍为尽力而为语义——丢信号只损失一次实时刷新，
  **SSE onopen 重拉 + report 202 后延迟数秒重拉**是标准容错路径
- 渲染约定：
  - 队列只显示未闭合 ask 卡与最近 wrap_up 卡；"已回答"置灰态卡片的数据源是
    **5.4 历史 GET**（answered=true），不在队列内
  - 队列纵向列表，每张卡 `main` 主显、`followUps` 折叠备选
  - "已问/划掉"标记为**纯客户端态**（服务端无感知、不回传）：已问未闭合 =
    客户经理照读了但 agent 还没消化答案
  - `status=listen` 显示"继续倾听"态占位
  - `status=wrap_up` 渲染为结束卡（视觉区分 + "结束录音"引导按钮）
  - 客户经理可无视结束卡继续上报，新卡照常追加
- 使用方式：客户经理自由访谈，随时瞄一眼平板扒拉队列，看到问题照读即可；
  闲聊与自发提问不受任何影响（片段照常上行）

DTO 结构（`answered`/`answerSummary` 均为题卡表真实状态，随行返回；
`cardId` 为闭合锚点与**分页游标锚点**——**渲染 key 与游标一律用 cardId**；
未闭合卡无 `answerSummary` 字段）：
```json
{
  "messageId": 6840...,
  "cardId": 6845...,
  "status": "ask",
  "answered": false,
  "main": "这个系统有哪些同事会用呢？比如生产部？人事行政？",
  "followUps": ["换个问法一", "换个问法二"],
  "createdAt": 1765...
}
```
已闭合卡示例（status 变 answered，队列不再返回；仅在历史 GET 出现）：
```json
{
  "messageId": 6840...,
  "cardId": 6845...,
  "status": "answered",
  "answered": true,
  "answerSummary": "客户确认用微信授权登录，员工入口在企微工作台",
  "main": "这个系统有哪些同事会用呢？比如生产部？人事行政？",
  "followUps": ["换个问法一", "换个问法二"],
  "createdAt": 1765...
}
```

### 5.4 题卡历史

```
GET /api/mobile/projects/{id}/interview/questions?after={cardId}&limit=20
```

- 倒序返回 `QuestionCardDto` 数组（最新在前）；数据源 = 题卡表**全量**
  （**含 message_id 未回填的孤儿卡**，2026-12-14 单通道修订——孤儿卡是活卡
  必须可见），**含已答卡**，`answered`/`answerSummary` 为表内真实状态——
  历史追溯、队列重建与"已回答"置灰态渲染的唯一数据源
- `after` 游标取 **cardId**（严格小于，主键恒在），`limit` 缺省 20、上限 100

### 5.5 访谈模式推荐业务流程

```
创建项目(mode=interview, 拿 projectId)
        │
        ▼
  客户经理提问 ──► ASR 转写 ──► POST interview/report (5.1)
        │                          │ 后台直通 Agent run
        │                          ▼
        │  SSE stream/questions 收 question_cards_changed 信号 (5.3)
        │                          │ 信号触发 GET (5.4) 重拉 → 本地过滤重建队列
        │◄─────────────────────────┘ 客户经理自主从队列挑问题照读
        └── 全程伴随 POST interview/recording (5.2, 60s 定长 chunk)
        │
        ▼  连续 3 轮无新信息 && 七维覆盖 && 已出查漏题卡
  队列出现 status=wrap_up 收尾卡 ──► 访谈结束（可无视，继续上报即出新快照）
                                   （后台一级交付继续整理需求/基线）
```

## 6. 自测脚本

仓库内附 `docs/android-api-test.py`（仅 Python 标准库，无第三方依赖）：

```bash
python3 docs/android-api-test.py --base http://127.0.0.1:8080 --token <token>
```

覆盖：网关存活 → 无/错 token 401 → 空/超长内容 400 → 正常上行 202（含 seq 递增）→ SSE 通道建立 → 提交不存在轮次 404。

`--mode interview` 进入访谈模式用例：interview 项目创建 → report 校验链（空 segments/时间轴倒挂/超时长 400、questionnaire 项目打访谈端点 400）→ 正常上报 202（片段落库 + 用户消息 + Start 直通）→ 录音 chunk 落盘 202 + 同 seq 幂等覆盖 → 题卡历史 GET 倒序分页。
