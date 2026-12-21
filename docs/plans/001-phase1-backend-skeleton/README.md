# 计划 001：后端骨架 + fac-ai-rs 核心复用 + 领域模型落库（第一阶段）

## 目标

建成可编译运行的后端骨架：单 crate 双 binary、八张表落库（领域五张 + chat_messages/agent_runs/agent_run_jobs 三张运行时表）、queue trait + PG 适配、agent 核心循环（含 HITL 中断恢复）、worker 消费者、gateway 最小 API + SSE。验证命令：`cargo check && cargo test && python .agents/skills/facai-selfcheck/scripts/selfcheck.py`。

> 本阶段不含：完整澄清问答引擎 prompt 打磨、前端 web/、基线快照生成逻辑（表与枚举先落）。

## 架构总览（本计划交付后的 src/ 全貌）

```
src/
├── lib.rs                      crate 根，#[cfg(test)] pub mod test
├── bin/
│   ├── gateway.rs              gateway 入口：加载配置→装配路由→监听
│   └── worker.rs               worker 入口：加载配置→消费循环→并发控制
├── shared/
│   ├── mod.rs
│   ├── config.rs               AppConfig 统一加载（唯一 env 读取点）
│   ├── models/                 sea-orm 实体（project/requirement/clarification/source/baseline/chat_message/agent_run/agent_run_job）
│   ├── schema/                 DTO（camelCase，前后端契约）
│   ├── state.rs                需求状态机领域服务（唯一流转入口）
│   ├── queue.rs                queue trait + PgJobQueue 适配器
│   ├── workspace_fs.rs         WorkspaceFs 受限读写助手
│   └── parser/                 解析器白名单（xlsx/csv/docx/pdf/ocr/transcribe）
├── agent/
│   ├── mod.rs
│   ├── session.rs              Session/RunStatus/SuspendedCall（拷贝自 fac-ai-rs，裁剪）
│   ├── store.rs                checkpoint 持久化/恢复（拷贝改造）
│   ├── loop_engine.rs          tool-calling 主循环 + HITL 挂起/恢复（拷贝裁剪）
│   ├── provider.rs             LLM 流式调用（genai）
│   └── tools/                  parse_document / workspace 文件 / ask_user（HITL 挂起点）
├── gateway/
│   ├── mod.rs
│   ├── api/                    projects / chat / requirements / baselines 路由
│   └── sse.rs                  SSE：PG 历史回放 + LISTEN/NOTIFY 实时
├── worker/
│   ├── mod.rs                  消费主循环 + 并发控制
│   ├── queue.rs                JobQueue 消费侧装配（唯一允许出现队列 SQL 的豁免点之外，实现已下沉 shared）
│   └── runner.rs               job → agent run → 状态回写 → NOTIFY 事件
├── migration/                  sea-orm 迁移（六张表）
└── test/                       测试归口（按功能点拆分，见各步骤测试清单）
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|---------|------|
| 01 | [01-crate-scaffold.md](./01-crate-scaffold.md) | Cargo 骨架、双 binary、AppConfig | 无 |
| 02 | [02-models-migrations.md](./02-models-migrations.md) | 八张实体 + 迁移 + 状态机 | 01 |
| 03 | [03-workspace-fs-parsers.md](./03-workspace-fs-parsers.md) | WorkspaceFs + 解析器白名单 | 01 |
| 04 | [04-queue-trait.md](./04-queue-trait.md) | queue trait + PgJobQueue | 02 |
| 05 | [05-agent-core.md](./05-agent-core.md) | agent 核心拷贝裁剪 + HITL | 01, 02, 04 |
| 06 | [06-agent-tools.md](./06-agent-tools.md) | 工具集：解析/文件/ask_user | 03, 05 |
| 07 | [07-worker-runner.md](./07-worker-runner.md) | 消费循环 + run 调度 + NOTIFY | 04, 05 |
| 08 | [08-gateway-api.md](./08-gateway-api.md) | REST + SSE + 入队 | 02, 04 |
| 09 | [09-spec-contracts.md](./09-spec-contracts.md) | spec/ 三件套契约初版 | 02, 05, 08 |
| 10 | [10-acceptance.md](./10-acceptance.md) | 全链路验收 | 全部 |

## 依赖关系图

```
01 ──► 02 ──► 04 ──► 05 ──► 06 ──┐
 │            │      │           ├─► 09 ─┐
 ├─► 03 ──────┼──────┴─► 07 ─────┤        ├─► 10
 │            └─────────► 08 ─────┘────────┘
```

- 可并行：02 ∥ 03（互不依赖）；06 ∥ 07（均只依赖 05）；09 可与 07/08 并行推进
- 05 是汇聚点（agent 核心依赖 01/02/04），排后

## 约定（继承 coding-rule.md）

- 依赖方向：仅 `agent→shared`、`worker→{agent,shared}`、`gateway→shared`，反向即红线
- import 一律 `use crate::` 绝对路径；错误 `?` 传播（anyhow/thiserror）；日志 tracing 禁 println；业务源码禁 unwrap/expect
- 命名 PascalCase/snake_case/UPPER_SNAKE；注释中文；队列 SQL 只在 PgJobQueue 内；fs 只经 WorkspaceFs；状态流转只走 `shared::state`
- fac-ai-rs 拷贝文件保持原结构对应关系，剥离 skills/MCP/memory/多租户钩子后删干净
