# 步骤 01：定稿门禁守卫（发起侧 + 执行侧 + 409 文案）

> 文件：`src/agent/tools/ask_user.rs`、`src/shared/baseline_domain.rs`、`src/gateway/api/questionnaire.rs`
> 依赖：[008/02-audit-domain](../008-elicitation-audit-ritual/02-audit-domain.md)（gate_status；可与 009/02 并行）

---

## 目标

ADR-014 收敛门禁的双落点：① 发起侧——`ask_user(purpose="baseline_seal")` 无全 closed 审计记录时拒绝出卷并附缺口清单；② 执行侧——`seal_baseline` 事务内兜底校验防旁路；③ gateway 定稿卷 submit 的 AuditGate 409 专门文案（沿 007 计划 MissingArtifacts 模式）。

---

## 模块结构

```
src/agent/tools/ask_user.rs           [改] call 启用 ctx，baseline_seal 前置守卫
src/shared/baseline_domain.rs         [改] BaselineError::AuditGate + seal_baseline 校验
src/gateway/api/questionnaire.rs      [改] AuditGate → 409 文案
src/test/agent/baseline_tools.rs      [改+增]
src/test/shared/baseline_domain.rs    [改+增]
src/test/gateway/baseline_seal_flow.rs [改+增]
```

---

## 核心定义

```rust
// ask_user.rs — call 签名不变（args, ctx），_ctx 改 ctx 启用 db：
async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
    if args.get("purpose").and_then(|v| v.as_str()) == Some("baseline_seal") {
        let db = ctx.db()?;   // 失败 → ToolResult::error
        let baseline = baseline_domain::active_baseline(db, ctx.project_id).await?;
        match audit_domain::gate_status(db, ctx.project_id, baseline.id).await? {
            GateStatus::AllClosed { .. } => {}   // 放行 → suspend（既有路径）
            GateStatus::OpenGaps { gaps, .. } => {
                return ToolResult::error(render_gate_reject(&gaps));  // 附缺口清单 + 引导补审
            }
            GateStatus::NoAudit => {
                return ToolResult::error("当前基线尚无完整性审计记录，无法发起定稿确认；\
                    请先补齐条目并等本轮对话收口审计（或对缺口发问卷确认）");
            }
        }
    }
    // 既有路径：render_questions → ToolResult::suspend
}

// baseline_domain.rs
#[error("完整性门禁未通过: {0}")] AuditGate(String);   // gap 摘要文本
// seal_baseline 事务内、现有闭合纪律/产物守卫之前追加：
// gate_status != AllClosed → return Err(AuditGate(render_gap_summary))
```

---

## 调用关系

```
ask_user(baseline_seal) ──gate_status──► audit_domain ──► 拒绝(error) 或 suspend 出卷
问卷 submit（定稿卷）──► seal_baseline ──gate_status──► AuditGate ──► gateway 409
```

---

## 设计要点

1. **双落点防旁路**：只守 ask_user 时，绕过 agent 的路径（直接调 seal 的未来功能/接口）会漏；只守 seal 时，模型无审计就出卷浪费用户一轮作答。发起侧省用户轮次，执行侧保语义刚性（ADR-013"工具即守卫"哲学）
2. **拒绝文本即行动清单**：error 正文直接列 `[维度] 缺口描述 → 建议提问`，模型下一轮可直接把它转成 ask_user 问卷——不需要额外工具往返
3. **seal 校验放事务内、先于既有闭合纪律**：与 007 计划 MissingArtifacts 同构；错误先后顺序 = 审计门禁 → 条目闭合 → 产物齐全（越靠前的越"上游"）
4. **既有测试适配**：所有直接调 seal_baseline 的既有用例（约 8 处）需种一条全 closed 审计记录 fixture——在 test/common 加 `seed_all_closed_audit(db, project_id, baseline_id)` 复用
5. 测试重点：无审计拒绝出卷、有 open gap 拒绝且文本含缺口、AllClosed 放行、seal 兜底三态、409 文案
