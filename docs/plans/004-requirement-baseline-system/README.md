# 004 - 需求基线体系与工具集（ADR-011 + ADR-013）

> 验证命令：`cargo test` + `python .agents/skills/facai-selfcheck/scripts/selfcheck.py`
> 决策依据：`decisions/011-requirement-baseline-system.md`、`decisions/013-agent-requirement-toolset.md`

## 目标

把需求基线从"静态快照表"升级为**变更周期容器**（open/sealed 生命周期、单一活跃基线、变更登记、条目只读守卫），并向 Agent 提供四个基线体系工具（工具即守卫）。产物归属基线（ADR-012）由 [005 计划](../005-artifact-owned-by-baseline/README.md)承接。

## 已拍板的设计语义（计划阶段锁定，编码不再决策）

1. **存量数据清空**：baselines 表现有行全是测试数据，迁移时清空 + 加 `status` 列
2. **定稿确认通道复用问卷**：ask_user 增加 `purpose` 可选字段（缺省 `ask`）；模型发起定稿确认时置 `purpose="baseline_seal"`，用户答卷提交 → gateway submit 识别 purpose → 调 seal。模型仍无 seal 权——seal 只由用户提交确认卷触发
3. **seal 驱动条目流转**：seal 事务内把本基线涉及条目 `confirmed → baselined`；若存在未 confirmed 条目 → 拒绝 seal（409，错误信息回问卷页签）
4. **状态机扩展一条边**：`baselined → drafted`（version+1，变更重开），**仅** 经 requirement_write 守卫路径可达（新周期修改旧条目）；transition() 合法表加行
5. **retire 用软删**：requirements 加 `deleted_at`，retire = 软删 + 变更登记（不扩状态机）；快照与看板一律过滤已删条目

## 架构总览

```
src/
├── migration/
│   └── m20251204_000001_baseline_system.rs   [改] baselines 清空+status / baseline_items / requirements.deleted_at / rounds.purpose
├── shared/
│   ├── models/
│   │   ├── baseline.rs                       [改] +status 枚举 BaselineStatus
│   │   ├── baseline_item.rs                  [新] 变更登记实体
│   │   ├── requirement.rs                    [改] +deleted_at
│   │   └── questionnaire_round.rs            [改] +purpose 枚举 RoundPurpose
│   ├── schema/api.rs                         [改] BaselineOut 扩展 + BaselineItemOut
│   ├── state.rs                              [改] 合法流转表 + baselined→drafted
│   ├── baseline_domain.rs                    [新] 基线生命周期唯一入口（create/active/seal/list）
│   └── requirement_domain.rs                 [新] 条目写唯一入口（Add/Modify/Retire + 自动登记 + 溯源）
├── agent/
│   ├── tools/
│   │   ├── mod.rs                            [改] ToolContext +db；注册表扩七件
│   │   ├── baseline_create.rs                [新]
│   │   ├── baseline_query.rs                 [新]
│   │   ├── requirement_query.rs              [新]
│   │   ├── requirement_write.rs              [新]
│   │   └── ask_user.rs                       [改] args +purpose 透传
│   └── session.rs                            [改] SuspendSnapshot 透传 purpose
├── worker/
│   ├── questionnaire.rs                      [改] ensure_rounds_on_suspend 落 purpose
│   └── runner.rs                             [改] ToolContext 组装传 db
├── gateway/
│   ├── api/
│   │   ├── baselines.rs                      [改] 列表带 status/进度 + GET active
│   │   ├── questionnaire.rs                  [改] submit 识别 purpose=baseline_seal → seal
│   │   └── projects.rs                       [改] create_project 同事务建基线 #1
│   └── mod.rs                                [改] 路由
└── test/                                     [新] baseline_domain / requirement_domain / tools / seal_flow / api
```

## 步骤索引

| 步骤 | 文件 | 内容 | 依赖 |
|------|------|------|------|
| 1 | [01-migration-entities.md](./01-migration-entities.md) | 迁移 + 四处实体/DTO 改造 | - |
| 2 | [02-baseline-domain.md](./02-baseline-domain.md) | 基线生命周期领域服务 | 1 |
| 3 | [03-requirement-domain.md](./03-requirement-domain.md) | 条目写服务（守卫+自动登记+溯源） | 1, 2 |
| 4 | [04-agent-tools.md](./04-agent-tools.md) | 四新工具 + ToolContext 注入 db + ask_user purpose | 2, 3 |
| 5 | [05-seal-flow.md](./05-seal-flow.md) | 定稿确认链路（purpose 落库 → submit 识别 → seal） | 2, 4 |
| 6 | [06-gateway-api.md](./06-gateway-api.md) | 基线 API 扩展 + 基线 #1 挂接 | 2 |
| 7 | [07-contract-tests.md](./07-contract-tests.md) | spec 三件套同步 + 测试补齐 + 验收 | 全部 |

## 依赖关系图

```
01 迁移实体 ──► 02 基线领域 ──► 04 agent 工具 ──► 05 定稿链路
     │              │    └────────► 06 gateway API          │
     └─────────────► 03 条目写服务 ────────────────────────►│
                                                            ▼
                                              07 契约 + 测试 + 验收
（02/03 可并行；04/05/06 依赖 02；05 依赖 04）
```

## 约定（继承 coding-rule.md）

- 依赖方向：domain 服务只落 `shared/`；agent/worker/gateway 一律 `use crate::shared::...`
- 错误：领域错误 `thiserror`（shared），gateway 映射为 4xx/5xx；业务代码禁 unwrap/panic
- 枚举 TEXT 列 snake_case；DTO `camelCase`；雪花 ID / 毫秒时间戳（`models/base.rs`）
- 注释中文，说明"为什么"；公开接口 `///` 文档注释
