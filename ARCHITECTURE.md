# fde-needs-manager 架构

> 本文件由 `/facai-init` 依据 `docs/origin/讨论稿.md` 决议记录生成。
> 架构变更时，手动更新本文件并同步 `.agents/pipeline.config.yaml` 的 `architecture` 段。

## 目标

FDE 现场需求管理：AI 主导的需求结构化引擎。FDE（销售）对话/传材料，Agent 把模糊的客户语言提炼为结构化、可验收的需求条目（用户故事 + 验收标准），文档是副产品。HITL 中断恢复让"人作为 Agent 的工具"成立。

## 模块清单

| 模块 | 职责 |
|------|------|
| shared | 领域模型与共享设施：sea-orm 实体（models）、DTO（schema）、配置加载、需求状态机领域服务、问卷条目闭合领域服务（questionnaire_domain，条目级提交/终态拒绝/自动收口，ADR-017）、queue trait + PG 队列适配（claim 同项目互斥）、WorkspaceFs（受限文件读写助手）、解析器白名单 |
| agent | Agent 运行时：tool-calling 循环、HITL 中断恢复（RunStatus / SuspendedCall / checkpoint）、澄清问答引擎、需求结构化提取、纪要总结执行体（summarizer，独立上下文，ADR-017）、产品原型输入装配与提示词（prototype_prompt，PRD 全文 + 索引 + 组装方法论 + 脚手架 registry 索引注入，ADR-021/024）、原型构建执行体（prototype_support，npm 受控子进程：固定命令 + cwd 钉死，prototype_build 工具与 worker 收口共用） |
| worker | 后台任务执行：从 PG 队列 claim job、调度 agent run、状态回写、SSE 事件产出、Summarize job（纪要总结 → 文件落盘 → 消息投影 → Start 联动）、Prototype job（batch=0 一次性 run → 脚手架落位/依赖预飞 → 收口兜底构建 → dist 登记，ADR-021/024；`scaffold.rs` 读脚手架模板是 domain-extra-rule §2 登记豁免点） |
| gateway | HTTP 边界：REST API、SSE 推送、鉴权、静态资源、任务入队（经 queue trait）、原型触发与目录级预览（/prototype + /artifacts/{aid}/preview/{*path}，ADR-021）、移动端点组 /api/mobile（token 中间件 + 片段上行 + 问卷专用 SSE，ADR-017） |

前端 `frontend/`（vite + react + ts + coss/Tailwind v4）本期不纳入流水线自检，脚手架落地后再增量纳入。

## 依赖方向

> 核心原则：依赖只能往下走，禁止反向。

```
┌─────────┐      ┌────────┐
│ gateway │      │ worker │   gateway 与 worker 互不依赖：
└────┬────┘      └───┬────┘   独立进程，经 PG 队列（任务）+ 事件流（SSE）解耦
     │               │
     │          ┌────▼────┐
     │          │  agent  │
     │          └────┬────┘
     │               │
     ▼               ▼
┌─────────────────────────┐
│         shared          │
└─────────────────────────┘
```

合法依赖方向（白名单）：

```
agent   → shared
worker  → agent
worker  → shared
gateway → shared
```

禁止的反向依赖（红线）：

```
shared → agent / gateway / worker   （共享层是依赖图底座）
gateway → agent                     （网关不经 Agent 运行时）
gateway ↔ worker                    （进程边界，只经队列与事件流）
agent   → gateway / worker          （运行时不感知进程边界）
```

## 分层约定

- **shared 是唯一落库/落盘/入队入口**：sea-orm 实体访问、WorkspaceFs（写入前校验 `workspace/{project_id}` 前缀）、queue trait 均定义在 shared；agent / worker / gateway 一律经 shared 协作
- **应用层三模块互不直依**：gateway 与 worker 是独立 binary（`src/bin/gateway.rs` / `src/bin/worker.rs`），复用同一 lib
- **前端只与 gateway 通信**
- workspace 目录（`workspace/{project_id}`）是服务器侧实现细节，前端不呈现，用户无感知

## 文件布局

```
src/
├── lib.rs
├── bin/
│   ├── gateway.rs
│   └── worker.rs
├── shared/          models/ · schema/ · config · events(SSE 事件信封唯一出口) · queue trait · workspace_fs · 领域服务（requirement_domain · questionnaire_domain 条目闭合 · interview_domain 访谈题卡/片段渲染/说话人校准，ADR-018）
├── agent/           loop_engine · session · store(checkpoint) · tools(十件，含 baseline_seal 闭合工具与 questionnaire_answer 问卷代答闭合，ADR-017；interview 模式七件 registry 含 ask_user/baseline_seal，ADR-018/019；prototype 模式双件 workspace_files + prototype_build，ADR-024) · prototype_prompt(原型输入装配/提示词/registry 索引嵌入) · prototype_support(npm 受控执行体：npm_exec / run_build) · auditor(独立上下文完整性审计，ADR-015) · translator(出卷题面人话化翻译者，ADR-016) · summarizer(纪要总结执行体，ADR-017)
├── gateway/         api/(chat · questionnaire 问卷读+条目级答卷提交 · requirements · llm · projects · baselines · meeting 移动端片段上行 · interview 访谈上报/录音 chunk/题卡历史，ADR-018) · sse/(主 stream + 问卷专用流 + 题卡专用流共用 LISTEN 骨架) · auth(移动端 token 中间件)
├── worker/          queue(消费者) · runner(job → agent run / Summarize 纪要 job；mode 装配/首问校准/历史折叠，ADR-018；Prototype 装配与收口，ADR-024) · scaffold(脚手架落位/依赖预飞，§2 登记豁免点) · questionnaire(问卷写侧：出卷/取代/作废 + 摘要聚合含未闭合轮次)
├── migration/       sea-orm 迁移
└── test/            测试归口（按功能点拆分文件）
frontend/            前端（vite + react + ts + coss/Tailwind v4，ADR-008），本期不入自检
scaffold/prototype/  原型脚手架模板（ADR-024，进仓）：vite+React MPA 工程 + coss/devl 组件源码
                     + registry-index.json 组件索引（编译期嵌入提示词）+ docs/ 精选文档 vendor
workspace/           运行时项目工作空间（服务器侧，不入库、不提交）
```

## 源码根目录

`src/`（Rust 单 crate，与 fac-ai-rs 同构布局，核心文件拷贝复用）

## 关键设计决议（摘要，全文见 docs/origin/讨论稿.md）

- PG 队列 `UPDATE ... FOR UPDATE SKIP LOCKED`，队列操作抽象 trait，后期写适配器切 MQ
- HITL 中断恢复复用 fac-ai-rs（~/workspace/rust/fac-ai-rs）：拷贝核心文件，剥离 skills/MCP/memory/多租户
- v1 无脚本沙箱；文件解析走固定解析器白名单（xlsx/csv/docx/pdf/OCR/音频转写），Rust 原生 crate 进程内实现
- 变更管理：需求基线体系（ADR-011），基线=变更周期 open/sealed，周期物化 copy-on-open，baselined 终态禁写；需求状态机三态 `drafted → confirmed → baselined`（ADR-004 修订）
- 安卓云会议接入（ADR-017）：片段上行进 worker 队列（Summarize job 与 run 串行，claim 同项目互斥）；条目级问卷提交（部分提交/终态拒绝/全终态自动收口）；模型代答经 questionnaire_answer 工具闭合（来源标记 meeting，与用户答案可区分）；纪要总结独立上下文执行体，失败隐形回退原文
