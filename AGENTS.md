# AGENTS.md

> 项目 agent 总入口：文档红线 + 编码流水线配置（原 `.agents/AGENTS.md` 已合并入本文件）。

## 文档废弃红线（强约束）

- 废弃的东西（决策、文档、代码、契约）一律**直接物理删除**。
- 禁止"保留原文 + 标记 Superseded / Deprecated / 废弃"的写法——墓碑残骸会持续污染 LLM 上下文，是 vibe coding 之毒。
- 取代关系只在**新文档中向前声明**（如 `Supersedes: NNN-xxx`）；被取代者从仓库中删除，不留原文。
- 索引（如 `decisions/README.md`）同步移除已删条目，编号不空洞（新决策可复用被删编号续接）。

## 前端变更组件优先级（必须遵守）

凡涉及前端变更时，第一顺位复用项目已有组件，第二顺位调用 devl 的相关工具和 skill 查询可复用组件，第三顺位调用 coss 相关工具和 skill 查询可复用组件，前面全部找不到可用的，先考虑用能找到的改，最后才考虑自己造轮子。

## 项目速览

- **一句话**：AI 主导的 FDE 需求结构化引擎——对话/传材料进，结构化需求条目出，HITL 中断恢复贯穿
- **后端语言**：Rust（单 crate，gateway/worker 双 binary）；**前端**：vite + react + ts + coss/Tailwind v4（`frontend/`，本期不入自检，ADR-008）
- **数据库**：PostgreSQL + sea-orm；**队列**：PG 队列（SKIP LOCKED）+ queue trait 抽象
- **核心复用**：HITL 中断恢复核心（checkpoint / SuspendedCall / PG 队列 / worker 主循环）拷贝自 `~/workspace/rust/fac-ai-rs`，剥离 skills/MCP/memory/多租户
- **决策与需求背景**：`docs/origin/讨论稿.md`（决议记录段为准）

## 目录结构

```
.agents/
├── pipeline.config.yaml                   ← 流水线配置
├── rules/
│   ├── coding-rule.md                     ← 编码规范（Rust）
│   ├── test-rule.md                       ← 测试规范
│   └── domain-extra-rule.md               ← 领域专用红线（queue trait / workspace 隔离 / checkpoint 事务 / 状态机入口）
├── skills/                                ← facai-* 技能
└── templates/
```

## 规则

- `rules/coding-rule.md`：`trigger: always_on`——编写代码前必须遵守
- `rules/test-rule.md`：`trigger: model_decision`——编写测试时必看
- `rules/domain-extra-rule.md`：`trigger: always_on`——领域专用红线

## 技能

- `/facai-decision`：维护 `decisions/` 决策存档（ADR）
- `/facai-plan`：依据 `docs/design/` 生成 `docs/plans/` 分步骤实现计划
- `/facai-coding`：依据 `docs/plans/` 落地为代码，完成后自动自检
- `/facai-contract`：行为契约更新方法论
- `/facai-selfcheck`：运行 `selfcheck.py` 代码自检（config 驱动）
- `/facai-review`：独立语义审核

## 关键约定

- **语言**：Rust（前端 TS 本期不入自检）
- **构建命令**：`cargo check`
- **测试命令**：`cargo test`
- **源码根**：`src/`（模块 = src/ 子目录：shared / agent / gateway / worker，依赖矩阵见 ARCHITECTURE.md）
- **架构全景**：`ARCHITECTURE.md`
- **行为契约**：`spec/`（agent-contract / api-contract / database-contract 三件套，随代码落地创建）
- **决策存档**：`decisions/`（ADR 编号模式）
- **实现计划**：`docs/plans/`
