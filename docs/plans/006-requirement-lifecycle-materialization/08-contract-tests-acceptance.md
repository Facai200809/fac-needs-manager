# 步骤 08：契约同步、测试与验收

> 文件：`spec/database-contract.md`、`spec/api-contract.md`、`spec/agent-contract.md`、`src/test/**`
> 依赖：[05](./05-agent-tools-alignment.md)、[06](./06-gateway-user-endpoints.md)、[07](./07-frontend-kanban-detail.md)（全部落地后收口）

---

## 目标

spec 三件套与新行为对齐（facai-contract 流程），测试矩阵覆盖物化/禁写/闭合硬纪律/用户双通道，全量验证通过。

---

## 模块结构

```
spec/
├── database-contract.md   ← requirements 表新列/枚举、snapshot entry 结构、闭合与物化口径
├── api-contract.md        ← 三个动作端点 + view=retired + SSE requirement_updated + 409 语义
└── agent-contract.md      ← requirement_write/query 语义域、questionnaire 溯源校验
src/test/
├── shared/state_transition.rs        ← 用例重写
├── shared/baseline_domain.rs         ← 物化/闭合用例
├── shared/requirement_domain.rs      ← 用户操作用例
└── gateway/requirements_api.rs       ← 端点集成用例
```

---

## 契约同步点（facai-contract 核对清单）

| 契约 | 变更 |
|------|------|
| database-contract | requirements：+baseline_id/origin_id 列；status 三值；需求状态流转唯一入口口径重写（三态四边、baselined 终态）；闭合计 = confirmed\|retired scope=open 基线；snapshot 条目含 originId；物化复制随 baseline_create 同事务 |
| api-contract | POST …/requirements/{rid}/confirm、/rollback、/retire；GET ?view=retired；SSE 事件 requirement_updated；409 no_open_baseline / not_confirmed、400 rationale_required |
| agent-contract | requirement_write：Add 起始态 drafted 挂 open 基线；Modify 目标 drafted/confirmed；sources kind=questionnaire + 轮次真实性校验（QuestionnaireRefInvalid）；requirement_query status 过滤三值、scope=active 基线 |

---

## 测试清单

```rust
// state_transition.rs（重写）
//   正向 drafted→confirmed→baselined 全链合法
//   confirmed→drafted version+1；drafted→confirmed / confirmed→baselined version 不变
//   baselined 无出边：任何 to 均拒绝（终态禁写第二道）
//   同状态幂等放行
//   （raw/clarifying 相关用例全部删除，不留尸体）

// baseline_domain.rs
//   create_baseline 物化：副本数 = 最新 sealed 基线未删条目数；origin_id 继承；version 顺延；sources 随行复制
//   物化排除 retired 行；首周期（无 sealed 历史）物化 0 条
//   物化失败 → 基线创建整体回滚（无半物化）
//   pending_count：只数 open 基线 drafted；副本 confirmed 不计
//   seal：open 基线存在 drafted → UnconfirmedItems；全 confirmed → 全员 transition baselined
//   snapshot 注入 originId；diff_from 按 origin_id 匹配 added/removed/updated

// requirement_domain.rs
//   Add：status=drafted、baseline_id=active、origin_id=自身 id、sources/rationale 强制
//   user_confirm：drafted→confirmed；幂等；confirmed→confirm 返回原条目
//   user_rollback：confirmed→drafted version+1；drafted → NotConfirmed
//   user_retire：rationale 必填；sources 缺省合法（豁免）；登记 retire + before_version
//   Modify/Retire 目标不属 active 基线（baselined 行）→ NotFound
//   list view=Active 只含 open 基线未删；view=Retired 只含已删行

// requirements_api.rs（集成）
//   POST confirm/rollback/retire 200 + SSE requirement_updated
//   无 open 基线 → 409 no_open_baseline；rollback 未确认 → 409；retire 空 rationale → 400
//   ?view=retired 过滤口径
```

---

## 验收

1. `cargo check` / `cargo test` 全绿
2. `python .agents/skills/facai-selfcheck/scripts/selfcheck.py` 通过（含 domain_checks：状态字面量旁路、依赖方向、测试归口）
3. facai-contract 核对：契约与代码零冲突
4. 手动验收（前端不入自检）：建项目 → 对话产生条目（待确认）→ 用户确认 → 定稿确认卷 seal（已归档）→ 开新周期（旧条目副本自动出现且为已确认）→ 副本回退/修改意见宏/废弃全链路；seal 时若存在待确认条目 → 409 明细卡
5. domain-extra-rule §5 三条红线经 facai-review 抽查：baselined 禁写、seal 硬纪律、无确认类模型工具
