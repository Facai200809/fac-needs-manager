# 步骤 7：契约同步 + 测试补齐 + 验收

> 文件：`spec/{database,agent,api}-contract.md`、`src/test/**`
> 依赖：步骤 1–6 全部

---

## 目标

spec 三件套与新代码同步（selfcheck 确定性缺失自动修补，语义项人工核对）；测试覆盖领域守卫与工具语义；全量验收。

---

## 模块结构

```
spec/database-contract.md   [改] baselines/baseline_items/requirements/rounds 表描述
spec/agent-contract.md      [改] ToolRegistry 七件 + ToolContext.db + ask_user purpose + 流转表扩展
spec/api-contract.md        [改] baselines 三端点 + create_project 挂接语义
src/test/shared/baseline_domain.rs        [新]
src/test/shared/requirement_domain.rs     [新]
src/test/agent/baseline_tools.rs          [新]
src/test/gateway/baselines_api.rs         [改]
src/test/gateway/baseline_seal_flow.rs    [新]
```

---

## 核心定义（测试清单 = 守卫语义清单）

```
baseline_domain：
  - create_baseline 在已有 open 基线时 → OpenExists
  - version_no 顺延（1→2→3）
  - seal：涉及条目全 confirmed → 快照全量未删条目 + diff 正确 + status=sealed
  - seal：存在未 confirmed 条目 → UnconfirmedItems，且基线仍 open（无部分生效）
  - seal：对 sealed 基线再 seal → AlreadySealed
  - ensure_initial_baseline 幂等（重复调用不建第二条）

requirement_domain：
  - 无 open 基线 → write_* 全部 NoOpenBaseline（Add/Modify/Retire 三操作分别断言）
  - Add → 条目 drafted/version=1 + baseline_items(add) + sources 落库
  - Modify confirmed 条目 → drafted/version+1 + items(modify, before_version)
  - Modify baselined 条目（新 open 周期）→ 合法，baselined→drafted 流转
  - Retire → deleted_at 置位 + items(retire)；快照不含已删条目
  - sources 为空 → MissingSource

agent 工具（tool_dispatch 风格，Mock db 或测试库）：
  - 四工具 spec 注册齐全；未知工具不变
  - requirement_write 无 open 基线 → error 结果（引导文案）
  - baseline_create OpenExists → error 结果
  - ask_user purpose 透传 → SuspendSnapshot.purpose 正确

seal 链路（gateway 集成测试，仿 questionnaire_api.rs）：
  - 出定稿确认卷 → round.purpose/baseline_id 正确
  - submit 定稿卷 → 基线 sealed + 条目 baselined + EV_BASELINE_SEALED NOTIFY
  - submit 定稿卷但有未确认条目 → 答卷成功 + 409 + 基线仍 open
```

---

## 设计要点

1. **测试清单与守卫一一对应**：每条体系红线（ADR-011 决策段）至少一个失败路径测试——守卫没测试等于没守卫
2. **契约先行修补**：database-contract 表清单由 selfcheck 自动补，但"语义行"（唯一入口、守卫口径）必须人工改写，禁止只加表名不改行为描述
3. **验收口径**：`cargo test` 全绿 + `cargo clippy` 零警告 + selfcheck 全过；前端不涉及（004 纯后端），浏览器联调随 005 验收
