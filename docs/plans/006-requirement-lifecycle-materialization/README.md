# 006：需求生命周期三态化与周期物化

> 依据：[讨论稿](../../research/2026-12-04-需求条目状态管理与基线闭合-讨论稿.md) → [ADR-004 修订](../../../decisions/004-requirement-state-machine-entry.md) / [ADR-011 修订](../../../decisions/011-requirement-baseline-system.md)

## 目标

需求状态机收敛为 `drafted → confirmed → baselined` 三态，条目挂基线 + origin_id 跨周期同一性，开新基线整集物化复制取代变更重开，用户获得确认/回退/废弃前端通道，看板三列与运行事实一一对应。

验证命令：`cargo check && cargo test`，最后 `python .agents/skills/facai-selfcheck/scripts/selfcheck.py`。

## 架构总览

```
src/
├── migration/m20251204_000003_requirement_lifecycle.rs   ← 加列 + 枚举收缩（无数据回填负担）
├── shared/
│   ├── models/
│   │   ├── requirement.rs            ← 枚举删 Raw/Clarifying；Model +baseline_id +origin_id
│   │   └── requirement_source.rs     ← SourceKind +Questionnaire
│   ├── state.rs                      ← 合法流转表三态化（baselined 无出边）
│   ├── baseline_domain.rs            ← create_baseline 物化事务 / pending_count / seal 校验新口径
│   ├── requirement_domain.rs         ← Add 挂基线 + 用户确认/回退/废弃入口 + 列表 scope
│   └── schema/api.rs                 ← RequirementOut +baselineId/originId；动作入参 DTO
├── agent/tools/
│   ├── requirement_write.rs          ← 语义域对齐 + questionnaire 溯源
│   └── requirement_query.rs          ← 列表 scope 透传
├── gateway/
│   ├── api/requirements.rs           ← 用户端点 confirm/rollback/retire + 已废弃筛选
│   ├── mod.rs                        ← 路由注册
│   └── (events.rs 在 shared)         ← SSE 事件 requirement_updated
└── test/                             ← 状态机/物化/用户操作/端点集成测试
frontend/src/
├── types.ts · api.ts                 ← DTO 同步 + 三个动作 API
├── pages/RequirementsPage.tsx        ← 三列看板 + 详情抽屉操作组 + 修改意见宏
├── components/ProjectOverview.tsx    ← 列定义同步
└── components/requirement-hint-card.tsx ← 跳转卡片（确认引导，预留废弃/回退位）
```

## 步骤索引

| 步骤 | 文件 | 内容 | 依赖 |
|------|------|------|------|
| 01 | [01-migration-entities.md](./01-migration-entities.md) | 迁移、实体、DTO 扩展 | — |
| 02 | [02-state-machine.md](./02-state-machine.md) | 状态机合法流转表三态化 | 01 |
| 03 | [03-baseline-materialization.md](./03-baseline-materialization.md) | 周期物化事务 + pending/seal 新口径 | 02 |
| 04 | [04-requirement-domain-user-ops.md](./04-requirement-domain-user-ops.md) | 领域服务：Add 挂基线 + 用户操作入口 | 03 |
| 05 | [05-agent-tools-alignment.md](./05-agent-tools-alignment.md) | Agent 工具语义域对齐 | 04 |
| 06 | [06-gateway-user-endpoints.md](./06-gateway-user-endpoints.md) | 用户端点 + SSE + 路由 | 04 |
| 07 | [07-frontend-kanban-detail.md](./07-frontend-kanban-detail.md) | 看板三列 + 抽屉操作组 + 宏 + 跳转卡 | 06 |
| 08 | [08-contract-tests-acceptance.md](./08-contract-tests-acceptance.md) | 契约同步 + 测试清单 + 验收 | 05, 06, 07 |

## 依赖关系图

```
01 ──► 02 ──► 03 ──► 04 ──┬─► 05 ──┐
                          └─► 06 ──┼─► 07 ──┐
                                   │        ├─► 08
                                   └────────┘
（05 与 06 无相互依赖，可并行）
```

## 约定（继承 coding-rule.md）

- 依赖方向：gateway/agent/worker → shared；本计划全部落库逻辑在 shared 领域服务
- import 一律 `use crate::`；错误 `?` 上传，领域错误 thiserror；日志 tracing；业务源码禁 unwrap/expect
- 状态流转唯一入口 `shared::state::transition`（domain-extra-rule §4）；baselined 禁写、闭合硬纪律、确认权在人（§5 新红线）
- DTO serde camelCase；注释中文说"为什么"
- 测试归口 `src/test/`；前端本期不入自检
