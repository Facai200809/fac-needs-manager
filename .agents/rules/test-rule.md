---
trigger: model_decision
description: 当需要编写测试代码时必看
---

# fde-needs-manager 测试代码规范

> 本规则始终生效。编写或修改任何测试代码前，必须遵守以下全部指令。
> 与 `coding-rule.md` 配套：后者约束业务代码，本文件约束测试代码。

---

## 1. 测试必须归口到 src/test/（红线）

**禁止随地大小测。**

- 测试统一放 `src/test/`，在 `lib.rs` 中以 `#[cfg(test)] pub mod test;` 登记
- 测试标识：`#[test]`（同步）/ `#[tokio::test]`（异步）
- **禁止**：业务源码内联 `#[cfg(test)] mod tests`；顶层 `tests/` 目录（cargo integration 目录在本项目禁用）；散落的临时 debug 测试代码
- 临时 debug 代码（打印、注释掉的试验代码）提交前必须清理

判定口诀：能进 `src/test/` 的不内联；都不允许污染业务源码。

## 2. 按功能点拆分测试文件（红线）

**禁止把所有测试堆进入口文件。**

- `src/test/` 下按被测模块建子目录：`src/test/agent/`、`src/test/worker/`、`src/test/shared/`、`src/test/gateway/`
- 测试入口文件（`mod.rs`）仅作模块登记，**不放测试函数**
- 测试用例按「功能点 / 被测单元」拆分到独立文件，文件名与被测对象对应（如 `loop_engine_resume.rs`、`queue_claim.rs`）
- 单个功能点私有 fixture 放同文件内；跨功能点复用的 fixture 上提 `src/test/common/`（只放 fixture/工具函数，不放测试）

反对两个极端：既禁止「一个文件装全部」，也禁止「每个测试一个文件」导致碎片化。

## 3. 测试组织与命名

- 测试函数名描述被测行为：`requirement_transitions_to_clarifying`、`claim_pending_job_skips_locked_rows` 风格
- 断言用 `assert_eq!` / `assert!` / `matches!`；异步测试标 `#[tokio::test]`
- 数据库相关测试优先用内存 sqlite 或 testcontainers PG；禁止测试直连生产库
- HITL 中断恢复类测试必须覆盖：挂起 → checkpoint 落库 → 恢复续跑 → 崩溃重启恢复 四条路径

## 4. 提交前自检

新增或移动测试文件后，确认：

```bash
# 运行自检（含测试归口检查）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py --fast

# 运行测试
cargo test
```
