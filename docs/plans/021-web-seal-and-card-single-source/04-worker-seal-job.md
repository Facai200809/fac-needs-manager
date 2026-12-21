# 步骤 04：worker——Seal job 执行体

> 文件：`src/worker/runner.rs`
> 依赖：[步骤 01](./01-events-and-job-kind.md)（JobKind::Seal、EV_SEAL_REJECTED）

---

## 目标

worker 消费 `JobKind::Seal`：复用 baseline_seal 工具的收口链路（审计 → seal 事务），结果经 SSE 事件反馈前端。

---

## 模块结构

```
src/worker/runner.rs   [改] job.kind match 新增 Seal 分支 + seal 执行函数
```

---

## 核心定义

```rust
// runner.rs match job.kind 新增分支（在 LLM resolve 之后——审计需要 provider）：
JobKind::Seal => {
    // 伪代码：
    // run_seal_job(deps, project_id, &provider, &job).await?
    // return Ok(())            // 无 run 语义，不走 run 收口
}

/// web 端基线定稿执行体（ADR-019）：镜像 baseline_seal 工具 call() 的守卫序列，
/// 差异仅两点——无定稿确认卷守卫（web 点击即人工定稿确认，防的是模型擅自闭合，
/// 此路径主体是人）；无对话纠偏通道（结果走 SSE 事件不走 tool_result）
async fn run_seal_job(
    deps: &WorkerDeps,
    project_id: i64,
    provider: &Arc<dyn Provider>,   // 与 runner 既有 resolve 产物同型
    job: &JobRow,
) -> anyhow::Result<()> {
    // 1. 活跃 open 基线（baseline_domain::active_baseline）
    //    None → fail job("无 open 基线") + EV_SEAL_REJECTED { reason } → return
    // 2. 内联完整性审计：auditor::run_audit(db, llm, project_id, run_id=0, batch=0, turn=0)
    //    - Skipped / OpenGaps / NoAudit → EV_SEAL_REJECTED { reason: 渲染缺口清单 } +
    //      fail job → return（基线保持 open，模型/用户可消化缺口后重试）
    //    - 审计执行异常 → 同上收口（不吞）
    // 3. seal_baseline(db, project_id, baseline.id)（事务内 AuditGate/UnconfirmedItems/
    //    MissingArtifacts 守卫全量兜底）：
    //    - Ok(b) → 成功路径 EV_BASELINE_SEALED 已由 seal_baseline 内部 NOTIFY，complete job
    //    - UnconfirmedItems(n) → EV_SEAL_BLOCKED { unconfirmedCount: n }（紫卡语义不变）+
    //      fail job
    //    - AuditGate/MissingArtifacts/其他 → EV_SEAL_REJECTED { reason: 错误文本 } + fail job
}
```

---

## 调用关系

```
gateway POST /baselines/seal（步骤 05）
      ↓ queue.enqueue(JobKind::Seal)
worker claim（同项目互斥，与 agent run 天然串行）
      ↓
run_seal_job: active_baseline → auditor::run_audit → seal_baseline
      ↓                          （worker→agent 合法依赖）
EV_SEAL_REJECTED / EV_SEAL_BLOCKED / EV_BASELINE_SEALED → SSE → 前端提示卡（步骤 07）
```

---

## 设计要点

1. **守卫序列单点复用**：审计 → 事务守卫的顺序、错误文案与 baseline_seal 工具一致；后续守卫演进两路径同步，不另造第二套收口逻辑。
2. **审计行溯源**：run_id=0/batch=0/turn=0 标记"非 run 内审计"（web 直触发无 run 上下文）；gate_status 按 project+baseline 读最新审计，与本行兼容。
3. **串行无新并发面**：Seal job 与 Start/Resume 同队列消费，claim 同项目互斥保证审计/seal 与 agent run 不并发写同一项目。
4. **失败语义对齐 run_failed 哲学**：所有失败收口点必发事件（seal_rejected/seal_blocked），前端不静默；job fail 文本与事件 reason 同源。
5. **LLM resolve 失败**：走既有 Summarize 式收口（fail job + EV_SEAL_REJECTED），不发 run_failed（无 run）。
