# 003：问卷问答独立存库实现计划

> 决策依据：`decisions/009-questionnaire-standalone-storage.md`（ADR-009）
> 调研材料：`docs/research/2026-12-03-问卷问答独立存库-讨论稿.md`
> 验证命令：`cargo check` && `cargo test` && `python .agents/skills/facai-selfcheck/scripts/selfcheck.py`

## 目标

问答独立成机制：Agent 挂起出卷落库（双表）、用户答卷走独立接口（校验完整性 + 自动拉起 Agent）、SSE 实时通知问卷变更、答案零丢失进入 LLM 上下文、聊天消息与问卷解耦（移除 answers 旧路径）、历史问卷摘要注入新 run 防重复提问。

## 架构总览

```
src/
├── shared/
│   ├── models/
│   │   ├── questionnaire_round.rs   [新增] 问卷轮次实体
│   │   ├── questionnaire_item.rs    [新增] 问题条目实体
│   │   └── mod.rs                   [修改] 登记
│   ├── schema/api.rs                [修改] 问卷 DTO + submit 入出参
│   ├── events.rs                    [新增] RunEvent + notify_event + EV_* 常量（自 worker 下沉）
│   └── (mod.rs)                     [修改] 登记 events
├── migration/
│   ├── m20251203_000001_create_questionnaire_tables.rs [新增] 建表迁移
│   └── mod.rs                       [修改] 登记
├── worker/
│   ├── questionnaire.rs             [新增] 出卷/幂等/作废/摘要聚合（读侧+写侧领域逻辑）
│   └── runner.rs                    [修改] 挂起出卷、收口作废、Start 摘要注入、事件常量改引用
├── gateway/
│   ├── api/
│   │   ├── questionnaire.rs         [新增] GET 列表/详情 + POST submit
│   │   ├── chat.rs                  [修改] 移除 answers 分支、抽出 decisions 构造复用
│   │   ├── requirements.rs          [修改] clarifications 段改从问卷表聚合
│   │   └── mod.rs                   [修改] 登记
│   ├── mod.rs                       [修改] 路由注册
│   └── sse.rs                       [修改] 白名单 + 事件常量改引用
└── test/                            [新增] 问卷相关测试（按 src/test 现有归口）

frontend/src/                        [修改] 问卷页签接入（不入自检，见步骤 09）
```

## 步骤索引

| 步骤 | 文件 | 内容 | 依赖 |
|------|------|------|------|
| 01 | [01-shared-models-migration.md](./01-shared-models-migration.md) | 问卷双表实体 + 建表迁移 | — |
| 02 | [02-shared-events-sink.md](./02-shared-events-sink.md) | notify_event/RunEvent/EV 常量下沉 shared（复用决策） | — |
| 03 | [03-shared-dto.md](./03-shared-dto.md) | 问卷 DTO + submit 入出参 | 01 |
| 04 | [04-worker-questionnaire-writer.md](./04-worker-questionnaire-writer.md) | worker 出卷/幂等/作废 + NOTIFY | 01, 02 |
| 05 | [05-gateway-query-sse.md](./05-gateway-query-sse.md) | GET 问卷接口 + SSE 白名单 | 02, 03 |
| 06 | [06-gateway-submit.md](./06-gateway-submit.md) | submit 接口：校验+事务+Resume 入队（G6 fail-fast） | 04, 05 |
| 07 | [07-summary-injection.md](./07-summary-injection.md) | Q3 历史问卷摘要注入新 run | 04 |
| 08 | [08-legacy-path-cleanup.md](./08-legacy-path-cleanup.md) | P3：移除 answers 旧路径 + clarifications 冻结聚合 | 06（含 E2E 门禁） |
| 09 | [09-frontend-questionnaire-tab.md](./09-frontend-questionnaire-tab.md) | 前端问卷页签 + 提交 + 占位消息 | 05, 06（与 07 可并行） |
| 10 | [10-e2e-acceptance.md](./10-e2e-acceptance.md) | E2E 验收清单 + selfcheck | 全部 |

## 依赖关系图

```
01 ──┬── 03 ──┬────── 05 ──┐
     │        │            ├── 06 ──┬── 08（P3，门禁：06 过 E2E）
     └── 04 ──┤            │        ├── 10（最终验收）
02 ──┬── 04 ──┴────────────┤        └── 09（前端）
     └──────────────── 05  │
07 ──（依赖 04，与 05/06/09 可并行）
```

## 约定（继承 coding-rule.md / domain-extra-rule.md）

- 依赖方向：`agent→shared`、`worker→agent/shared`、`gateway→shared`；gateway/worker 互不 import
- import 用 `use crate::` 绝对路径；模块在 mod.rs 登记；可见性最小化
- 错误 `?` + anyhow 向上传播；业务代码禁 unwrap/expect/panic；日志 tracing 结构化、禁 println
- sea-orm 实体放 `shared/models/`，DTO 放 `shared/schema/`，DTO `#[serde(rename_all = "camelCase")]`
- 雪花 ID 用 `shared::models::base::next_id`（53 位）；时间戳 `now_millis`
- 枚举 TEXT 列 snake_case；迁移 `create table if not exists` 幂等
- 注释中文，说明"为什么"；文件头 `//!` 模块注释
- 队列入队只经 queue trait；`pg_notify` 事件统一走 `shared::events::notify_event`
- P3 删除代码彻底删除，不留尸体；契约变更落地后走 /facai-contract 同步 spec/
