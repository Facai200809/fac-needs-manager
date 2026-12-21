# 步骤 01：物理删除 web 直触发旁路

> 文件：`src/shared/events.rs`、`src/shared/models/agent_run_job.rs`、`src/gateway/api/baselines.rs`、`src/gateway/mod.rs`、`src/worker/runner.rs`、`src/test/worker/runner_seal.rs`、`src/test/worker/mod.rs`、`src/test/gateway/baseline_seal_flow.rs`
> 依赖：无

---

## 目标

把 021 引入的 web 直触发旁路从代码库中物理删除（不留兼容层），编译零错误、受影响测试同步清理。

---

## 模块结构

```
src/shared/events.rs            删 EV_SEAL_REJECTED 常量
src/shared/models/agent_run_job.rs  删 JobKind::Seal 变体 + as_str 映射
src/gateway/api/baselines.rs    删 seal_baseline_endpoint / SealAcceptedDto / JobKind、NewJob import
src/gateway/mod.rs              删 POST /baselines/seal 路由行
src/worker/runner.rs            删 run_seal_job、JobKind::Seal 分支、resolve 失败 Seal 分支、
                                    EV_SEAL_REJECTED / baseline_domain import
src/test/worker/runner_seal.rs  整文件删除
src/test/worker/mod.rs          删 runner_seal 登记
src/test/gateway/baseline_seal_flow.rs  删 seal_baseline_enqueues_seal_job /
                                    seal_endpoint_rejects_without_open_baseline 两用例及其
                                    专属 helper（seed_bare_project / post_seal）
```

---

## 核心定义

删除点核对清单（编码时逐项 grep 验证归零）：

```
JobKind::Seal          → src/shared/models/agent_run_job.rs、src/worker/runner.rs
"seal"（as_str 映射）   → src/shared/models/agent_run_job.rs
run_seal_job           → src/worker/runner.rs
seal_baseline_endpoint → src/gateway/api/baselines.rs、src/gateway/mod.rs
SealAcceptedDto        → src/gateway/api/baselines.rs
EV_SEAL_REJECTED       → src/shared/events.rs、src/worker/runner.rs
runner_seal（测试）     → src/test/worker/runner_seal.rs、src/test/worker/mod.rs
```

保留（不得误删）：

```rust
// src/shared/events.rs —— 保留
pub const EV_SEAL_BLOCKED: &str = "seal_blocked";      // baseline_seal 工具 UnconfirmedItems 路径仍用
pub const EV_BASELINE_SEALED: &str = "baseline_sealed"; // seal_baseline 事务成功路径仍用

// src/worker/runner.rs —— run_summarize_job 及 Summarize resolve 失败分支保留
```

---

## 调用关系（删除后）

```
删除前：POST /baselines/seal → enqueue(JobKind::Seal) → run_seal_job → auditor/seal_baseline
删除后：唯一闭合入口 = 对话 run → 模型调 baseline_seal 工具 → auditor/seal_baseline（不变）
```

---

## 设计要点

1. **物理删除不留墓碑**：文档废弃红线，禁止保留"Deprecated/Superseded"残骸。
2. **baseline_domain::active_baseline / seal_baseline 是领域层公共函数**，步骤 01 不动它们（gateway 侧 get_seal_blocked 等既有接口不涉及）。
3. `baseline_domain` import 在 runner.rs 中仅 run_seal_job 使用，删除后同步移除 import，避免 unused warning。
4. 编译验证：`cargo check --tests` 零错误零警告。
