# 步骤 04：runner 编排接入（收口跑审计 + digest 注入 + 事件）

> 文件：`src/worker/runner.rs`、`src/shared/events.rs`
> 依赖：[步骤 03](./03-auditor.md)（auditor）

---

## 目标

ADR-015 决策 1 的触发落地：batch 自然收口（Completed）后自动执行审计；下一轮 Start/Resume 时把审计摘要 + open 缺口以 digest 注入执行者 system prompt（决策 5 的跨轮存活消费端）；审计完成事件通知前端。

---

## 模块结构

```
src/worker/runner.rs        [改] run_one Completed 分支 / build_session
src/shared/events.rs        [改] EV_AUDIT_COMPLETED 常量
src/test/worker/runner_audit.rs   [增]
```

---

## 核心定义

```rust
// events.rs
pub const EV_AUDIT_COMPLETED: &str = "audit_completed";
// payload: { auditId, closedCount, gapCount, gate: "all_closed"|"open_gaps"|"no_audit" }

// runner.rs — Completed 分支编排（Start 与 Resume 共用）：
// 现有逻辑：LoopOutcome::Completed { text } => { deferred 重挂起判定 / finish_run / notify }
// 插入点：在收口状态回写**之后**、queue.complete 之前（审计失败不影响已完成的 run 状态）
if let LoopOutcome::Completed { .. } = outcome.0 {
    match auditor::run_audit(&deps.db? /* WorkerDeps */, project_id, coord.id, coord.batch, coord.turn.unwrap_or(0)).await {
        Ok(AuditOutcome::Recorded { audit_id, gate }) => {
            notify_event(&deps.db, &RunEvent { project_id, kind: EV_AUDIT_COMPLETED, payload: ... })?;
        }
        Ok(AuditOutcome::Skipped { .. }) => {}
        Err(e) => tracing::warn!(error = %e, "收口审计失败，gate 将拦定稿"),  // 降级不失败
    }
}

// build_session 扩展：审计 digest 与问卷 digest 并列注入
fn build_session(deps, project_id, start_batch,
                 prior_answers_digest: Option<String>) -> Session {
    let mut system_prompt = SYSTEM_PROMPT.to_string();
    // 既有问卷 digest 注入保持不变
    // 新增：audit_domain::audit_digest(...) → Some(text) 时追加：
    // "\n\n当前完整性审计（七维，每轮收口自动更新）：\n{text}\n提问选题必须优先消化上述缺口。"
}
```

注意：build_session 是同步构造函数，audit_digest 查询提升到 run_one 的 Start/Resume 分支提前执行后作为参数传入（新增 `audit_digest: Option<String>` 参数），build_session 保持无 IO。

---

## 调用关系

```
run_one(Start/Resume)
  ├─► engine.run(...) ─► LoopOutcome::Completed
  │     └─► auditor::run_audit ─► record_audit ─► EV_AUDIT_COMPLETED
  ├─► audit_domain::audit_digest（Start/Resume 组会话前）
  └─► build_session(deps, ..., answers_digest, audit_digest)
        └─► system_prompt += 引导段 + 审计摘要 + 缺口清单
```

---

## 设计要点

1. **审计挂 Completed 分支尾部而非 engine 内部**：LoopEngine 保持纯粹（tool-calling 循环），编排归 runner——与既有问卷摘要/收口判定同层，不引入 engine 对审计的感知
2. **Suspended 不跑审计**：挂起是中间态（问卷在途），条目集未定；收口（completed）才是 ADR-015 定义的"batch 收尾"。BudgetExhausted/Failed 同样不跑——无新条目产出，跑审计只会产出噪音
3. **审计失败降级不降正确性**：主 run 已收口、job 照常 complete；缺失的审计表现为 gate=NoAudit 拦定稿，用户下次对话即再触发——正确性由门禁兜底，可用性不受审计故障影响
4. **digest 注入复用问卷 digest 通道**：同一 system_prompt 追加点、同一"避免重复提问"逻辑域，不新建注入机制
5. 测试：runner_audit 用 mock provider 覆盖——Completed 后产生审计记录与事件、审计失败 run 仍 completed、digest 注入文本包含缺口描述、Suspended 不产生审计
