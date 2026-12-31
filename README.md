# fac-needs-manager · FDE 需求结构化引擎

> **一句话定位**：让 AI 主导需求调研——销售/FDE 用自然语言和材料说话，Agent 把模糊的客户语言提炼成结构化、可验收的需求条目（用户故事 + Gherkin 验收标准），并在关键节点暂停等人确认。
>
> **One-liner**: An AI-led requirement engineering workspace for field engineers — messy customer input in, structured and acceptance-ready requirement items out, with humans in the loop at every irreversible step.

**中文** | [English](#english)

---

## 要解决的问题

一线销售（本项目称 FDE）最懂客户，但不懂需求工程：访谈记录散在聊天里，需求写在 Word 里，验收标准靠开发补，变更靠口头同步。等需求传到研发，原话已经失真。

这个项目把「需求工程方法论」编码进 Agent：

- **对话就是录入**：不用填复杂表单，聊天、传会议录音/文档即可；
- **结构化才是资产**：每轮对话后，需求条目、澄清记录、来源原话都落库；
- **确认权在人**：需求条目 `drafted → confirmed → baselined` 三态，Agent 只能提议，不能替人定稿；
- **变更可追溯**：基线 = 一个变更周期，open 期可改、sealed 后冻结，产物按基线归属；
- **现场也能用**：安卓端会议片段上行、访谈题卡、移动端问卷，覆盖「客户就在旁边」的场景。

---

## 核心能力（按代码现状）

| 能力 | 状态 | 说明 |
|---|---|---|
| 对话式需求澄清 + 结构化提取 | ✅ | 单一 tool-calling 循环；需求条目落库，保留客户原话来源 |
| HITL 中断恢复 | ✅ | 挂起 `ask_user` → 等待 → `resume`，checkpoint 单事务落库（复用 fac-ai-rs 内核） |
| PG 队列 + 独立 worker | ✅ | `FOR UPDATE SKIP LOCKED` claim；gateway / worker 双 binary |
| 澄清问卷（出卷 / 条目级提交 / 自动收口） | ✅ | 问卷独立生命周期，条目级终态与拒绝 |
| 需求基线体系 | ✅ | open / sealed 周期，条目物化复制，产物归属基线 |
| 完整性审计 | ✅ | 独立上下文审计执行体，七维证据规则 + 缺口登记 |
| 会议纪要管线（安卓片段上行） | ✅ | Summarize job 与 run 串行，失败回退原文 |
| 访谈模式（题卡 / 录音 chunk / 说话人校准） | ✅ | 移动端专用 SSE 与题卡状态表 |
| 产品原型管线 | ✅ | sealed 基线驱动生成 vite+React 原型工程，构建 dist 后登记预览（devl+coss 脚手架，ADR-024） |
| Web 前端 | ✅（基础） | 对话 / 需求看板 / 产品原型 / 设置四个导航页，另有项目与模型页；`frontend/` 暂未纳入自检流水线 |

> 本仓库此前没有根目录 README；本文件为新增，内容以 `ARCHITECTURE.md`、`spec/`、`decisions/` 与 `src/` 实际代码为准。

---

## 架构

```mermaid
flowchart TB
    U["Web 前端 / 安卓端"] --> GW["gateway 进程<br/>REST · SSE · 鉴权"]
    GW -->|"入队"| Q[("PG 队列<br/>claim 同项目互斥")]
    Q --> WK["worker 进程<br/>job → agent run"]
    WK --> AG["agent 主循环<br/>tool-calling"]
    AG --> T["13 个工具<br/>需求 · 基线 · 问卷 · 访谈 · 原型"]
    AG --> H["HITL 挂起 / 恢复<br/>事务性 checkpoint"]
    GW --> DB[("PostgreSQL<br/>业务表 + 队列 + 事件")]
    WK --> DB
    AG --> DB
    H --> DB
```

> `shared` 不在图中单列：它是 gateway / worker / agent 共用的底座，承担 models、schema、queue trait、WorkspaceFs 与领域服务，所有落库、落盘、入队都经它完成。

> gateway 与 worker 是独立 binary，互不依赖；两者只经 PG 队列与 SSE 事件流协作。

依赖白名单：`worker → agent`、`worker/gateway → shared`、`agent → shared`；反向依赖、`gateway → agent`、`gateway ↔ worker` 均为红线。

**HITL 内核来自 fac-ai-rs**：`RunStatus::Waiting`、`SuspendedCall`、`CheckpointDelta / CheckpointRestore`、PG 队列 claim 与 worker 主循环按文件拷贝，剥离 skills / MCP / memory / 多租户后按本项目领域模型改造。复用而不是重写，是为了把「中断—恢复」的一致性保证直接继承过来。

**13 个工具**：`parse_document`、`workspace_files`、`ask_user`、`baseline_create`、`baseline_query`、`baseline_seal`、`requirement_query`、`requirement_write`、`artifact_registry`、`questionnaire_answer`、`interview_question`、`interview_answer`、`prototype_build`（原型模式专属，ADR-024）。

---

## 截图 / GIF 占位说明

仓库当前**没有**提交界面截图。首屏建议补：

| 位置 | 内容 | 采集要求 |
|---|---|---|
| `docs/assets/screenshots/chat-cards.png` | 对话页：Agent 以结构化卡片提问（选项按钮） | 展示「问题卡 + 需求条目卡」，隐去客户名称 |
| `docs/assets/screenshots/kanban.png` | 需求看板：按 `drafted / confirmed / baselined` 分列 | 至少 5 张卡，体现状态流转 |
| `docs/assets/gifs/elicit.gif` | 20 秒：客户原话 → Agent 提问 → 人确认 → 条目入看板 | 1080p、≤10MB |

---

## 跑起来（gateway + worker 两个进程）

前置：Rust 1.85+、PostgreSQL 14+、Node.js。

```bash
cp config.example.toml config.toml   # 填 [database].url 与 [llm] providers/models
cargo run --bin gateway               # 终端 1：HTTP + SSE（默认 8080）
cargo run --bin worker                # 终端 2：PG 队列消费
```

前端：

```bash
cd frontend && npm install && npm run dev
```

测试与自检：

```bash
cargo test
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

---

## 实测指标

> 口径：**代码静态清点**（commit [`97f7806`](https://github.com/Facai200809/fac-needs-manager/commit/97f7806)，2026-12-21），非压测数据。

| 指标 | 数值 | 复现命令 |
|---|---:|---|
| Rust 源码行数 | 31,406 | `find src -name '*.rs' \| xargs wc -l \| tail -1` |
| 前端 TS/TSX 行数 | 18,857 | `find frontend/src -name '*.ts' -o -name '*.tsx' \| xargs wc -l \| tail -1` |
| Rust 测试函数 | 285（`#[test]` 53 + `#[tokio::test]` 232） | `grep -rc '#\[test\]\|#\[tokio::test' --include=*.rs src \| awk -F: '{s+=$2} END{print s}'` |
| Agent 工具 | 12 | `grep -rh 'name: "' src/agent/tools/*.rs \| grep -v 'pub name' \| wc -l` |
| HTTP 路由声明 | 38 | `grep -rn '\.route(' src/gateway \| wc -l` |
| ADR | 22 | `ls decisions/*.md \| grep -v 'README' \| wc -l` |
| 行为契约 | 3 份（agent / api / database） | `ls spec/*-contract.md \| wc -l` |

---

## 技术栈

Rust 2024 · axum · tokio · sea-orm + PostgreSQL（含 LISTEN/NOTIFY）· PG 队列（SKIP LOCKED）· SSE · genai · React 19 + Vite + TypeScript + Tailwind v4 + coss。

---

<a id="english"></a>
## English

### What it is

fac-needs-manager is an **AI-led requirement engineering engine for field engineers**. Sales talk and upload materials; the agent turns vague customer language into structured requirement items (user stories + Gherkin acceptance criteria), pausing for human confirmation at every irreversible step.

### Design highlights

- One tool-calling loop with HITL suspend/resume (`ask_user` → `Waiting` → `resume`), checkpointed transactionally.
- Gateway and worker are separate binaries, decoupled by a PostgreSQL queue (`FOR UPDATE SKIP LOCKED`), so capacity can scale independently.
- Requirement states `drafted → confirmed → baselined`; only humans confirm. Baselines represent change cycles and own their artifacts.
- Separate audit agent, questionnaire lifecycle, meeting summarization, interview mode and HTML prototype pipeline.
- The HITL kernel is **reused from fac-ai-rs** by copying core files and stripping skills/MCP/memory/multi-tenancy — consistency guarantees come for free.

### Quick start

```bash
cp config.example.toml config.toml   # fill database URL and LLM providers/models
cargo run --bin gateway               # terminal 1
cargo run --bin worker                # terminal 2
cd frontend && npm install && npm run dev
```

### Verified metrics (static snapshot)

31,406 lines of Rust · 18,857 lines of frontend TS/TSX · 285 Rust test functions · 12 agent tools · 38 HTTP routes · 22 ADRs · commit `97f7806`.
