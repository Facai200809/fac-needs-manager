# 步骤 08：测试

> 文件：`src/test/`（按功能点拆分）
> 依赖：步骤 01–06

---

## 目标

覆盖领域守卫、gateway 校验、worker 分支装配与收口的自动化测试；DB 测试一律走 FDE_TEST_DATABASE_URL 独立测试库（铁律：严禁指向开发库，跑前先确认目标库非开发库）。

---

## 测试清单

### test/shared/artifact_prototype.rs（新）

| 用例 | 断言 |
|------|------|
| 枚举序列化 | Prototype ↔ "prototype" 双向；as_dir_name == "prototype" |
| register_prototype 首次登记 | sealed 基线 + prototype_work/ 目录 → 搬运到 artifacts/prototype/baseline{n}/、relative_path 指向 index.html、登记行 INSERT |
| 覆盖登记清目录 | 预置旧文件（如 stale.css）→ 二次登记后目录内旧文件不存在 |
| sealed 例外只放行 prototype | register_artifact(acceptance) 对 sealed 基线仍拒绝 BaselineSealed |
| 非 sealed 基线拒绝 | register_prototype 指向 open 基线 → 错误 |
| 源目录缺失 | SourceMissing |
| 路径越界 | source_dir 带 `../` → InvalidPath |
| find_prototype | 按 baseline 精确命中 / 无行 None / 跨项目隔离 |

### test/gateway/prototype_api.rs（新）

| 用例 | 断言 |
|------|------|
| 触发 202 | sealed 基线缺省 → 入队 kind=prototype、payload.baselineId 正确、instruction=None |
| 显式基线校验 | 未 sealed / 跨项目 baselineId → 400 |
| 无 sealed 历史 | 400 no_sealed_baseline |
| 预览正常路径 | preview/index.html → 200 text/html; charset=utf-8 |
| 预览穿越 | {*path}=../requirements.md → 404；越出原型根 → 404 |
| 非 prototype 行 | 用五类产物 aid 调预览 → 404 |

### test/worker/prototype_run.rs（新）

| 用例 | 断言 |
|------|------|
| 分支装配 | prototype job → run 创建 batch=0、registry=prototype（specs 仅 workspace_files）、系统提示词含 PRD 全文与两段索引、种子落盘 _seeds/ |
| 完成收口登记 | Mock LLM 产出 prototype_work/ 文件 → run completed + artifacts 出现 prototype 行 + EV_ARTIFACT_UPDATED |
| 预算收口 | max-turns 耗尽 → budget_exhausted（不登记） |
| 迭代桩 | payload.instruction=Some → job failed（占位桩生效） |
| 消息隔离 | prototype run 消息 batch=0；聊天历史/流回放不含 batch=0 行（步骤 06 的过滤口径核实） |

### test/shared/prototype_prompt.rs（新，纯内存）

- build_prototype_system_prompt：PRD 全文在场、索引含全部产物与条目、三步方法论关键词、种子路径指引
- collect_inputs 对缺 PRD → Err

---

## 设计要点

1. LLM 侧全部 Mock provider（既有测试基建），不触网
2. 测试库连接统一走 connect_test_db（statement-cache-capacity=0 全局配置已生效）；i64 字面量 `1i64` 纪律在断言里同样遵守
3. 消息隔离用例是聊天流零侵入的回归护栏：若未来聊天历史查询改动遗漏 batch 过滤，此用例先红
