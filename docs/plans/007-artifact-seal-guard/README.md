# 007：产物闭合守卫与产物产出引导（ADR-012 修订 2026-12-07）

> 决策依据：`decisions/012-artifact-owned-by-baseline.md` 修订记录（2026-12-07）；红线依据：`domain-extra-rule.md` §5「产物闭合守卫」

## 目标

1. **产物闭合守卫**：`seal_baseline` 前置条件 = open 基线在本周期内登记齐全部 5 类产物（每类至少一条登记行），缺类拒绝并提示缺项，永不放行
2. **产物产出引导**：system prompt 增加"信息收集充分即主动产出对应文档并登记，五类齐全是闭合前提"；artifact_registry 工具描述同步
3. **契约同步**：spec/ 三件套反映新 seal 前置条件与 409 语义

验证命令：`cargo check && cargo test && cargo clippy -- -D warnings`，最后 `python .agents/skills/facai-selfcheck/scripts/selfcheck.py`。

## 架构总览

```
src/
├── shared/
│   └── baseline_domain.rs        [改] seal_baseline 产物齐全校验（守卫唯一落点，事务内）
│                                 [改] BaselineError 新增 MissingArtifacts(Vec<ArtifactType>)
├── gateway/
│   └── api/questionnaire.rs      [改] 定稿卷 submit 的 MissingArtifacts → 409 专门文案
├── worker/
│   └── runner.rs                 [改] SYSTEM_PROMPT 追加产物产出引导段
├── agent/
│   └── tools/artifact_registry.rs [改] 工具 description 追加闭合前提
└── test/
    ├── common/mod.rs             [增] seed_all_artifacts 复用 fixture
    ├── shared/baseline_domain.rs [改+增] 既有 seal 用例补产物种子；新增守卫用例
    ├── shared/requirement_domain.rs [改] seal 调用点补产物种子
    ├── shared/artifact_domain.rs [改] seal 调用点补产物种子
    ├── gateway/requirements_api.rs  [改] seal 调用点补产物种子
    └── gateway/baseline_seal_flow.rs [改+增] seal 链路补种子；新增 MissingArtifacts 409 用例

spec/
├── agent-contract.md             [改] artifact_registry 行补闭合前提
├── api-contract.md               [改] 答卷 submit 409 语义补产物缺失
└── database-contract.md          [改] seal 不变量补产物齐全
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|---------|------|
| 01 | [01-seal-guard.md](./01-seal-guard.md) | shared：MissingArtifacts 错误 + seal_baseline 事务内产物齐全校验 | 无 |
| 02 | [02-gateway-conflict.md](./02-gateway-conflict.md) | gateway：定稿卷 submit 的 MissingArtifacts → 409 文案 | 01 |
| 03 | [03-system-prompt.md](./03-system-prompt.md) | worker：SYSTEM_PROMPT 产物产出引导 | 无（可并行） |
| 04 | [04-registry-tool-desc.md](./04-registry-tool-desc.md) | agent：artifact_registry 工具描述同步 | 无（可并行） |
| 05 | [05-tests.md](./05-tests.md) | 测试：seed_all_artifacts fixture + 既有用例适配 + 守卫新用例 | 01, 02 |
| 06 | [06-contracts-acceptance.md](./06-contracts-acceptance.md) | spec 契约同步 + 全量验收 | 01–05 |

## 依赖关系图

```
01 seal 守卫 ──► 02 gateway 409 ──► 05 测试 ──► 06 契约+验收
   │                                    ▲
   └────────────────────────────────────┘
03 system prompt ──┐（独立，可并行）
04 tool 描述 ──────┴──► 06
```

## 约定（继承 coding-rule.md）

- 依赖方向：改动全部落在 shared / gateway / worker / agent / test 既有文件，无新模块、无新依赖 crate
- 错误处理：领域错误用 thiserror（BaselineError 已有），gateway 层 409 沿用现有 `(StatusCode, String)` 元组风格
- 守卫校验在 seal 事务内完成（domain-extra-rule §3 同哲学：校验与状态翻转原子），永不放行
- 注释中文，说明"为什么"；公开接口 `///` 文档注释

## 明确不做（边界）

- **不做前端改动**：409 文案走既有问卷页签错误展示通道，前端无需感知新错误类型
- **不做 artifacts 表结构变更**：守卫只读登记行，唯一索引 (baseline_id, artifact_type) 已够用
- **不继承上一周期产物**：每周期必须重新登记齐 5 类（决策已定，v2 周期产物与 v1 文件天然隔离，副本冗余允许）
