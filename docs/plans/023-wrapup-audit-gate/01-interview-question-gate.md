# 步骤 01：interview_question 工具 wrap-up 审计闸门

> 文件：`src/agent/tools/interview_question.rs`
> 依赖：无（本计划核心步骤）

---

## 目标

`status=wrap_up` 时先内联跑 `auditor::run_audit`，AllClosed 才落库收尾卡；OpenGaps / Skipped / NoAudit / 审计 Err 一律拒绝出卡并返回可行动的 error 文本。硬拦截无逃生。

---

## 模块结构

```
src/agent/tools/interview_question.rs   [改] call() 增加 wrap_up 闸门分支 + spec() description 更新
src/agent/auditor.rs                    [复用] run_audit(db, llm, project_id, run_id, batch, turn) -> AuditOutcome
src/agent/tools/baseline_seal.rs        [参考件] L90-L137 内联审计三态分支的同构写法
src/shared/audit_domain.rs              [复用] GateStatus 三态 + render_gap_list(gaps)
```

---

## 核心定义

`call()` 现有流程：解析 status → main 校验 → 落库 → 序列化返回。闸门插在 **main 校验之后、落库之前**（拒绝的卡绝不进表、不进对话历史）：

```rust
// 伪代码：wrap_up 分支（插在 main 非空校验后）
if matches!(status, QuestionCardStatus::WrapUp) {
    let llm = ctx.llm()?;        // 现有方法：None 注入 → "LLM 解析器未注入…" error
    let run_id = ctx.run_id()?;  // 现有方法：None 注入 → error
    // db 已在后续落库前取，闸门需提前取（复用现有 ctx.db() 模式）

    let outcome = match auditor::run_audit(
        db, llm, ctx.project_id, run_id,
        ctx.batch as i32, ctx.turn as i32,   // 与 baseline_seal L96-L97 完全同款
    ).await {
        Ok(o) => o,
        Err(e) => return ToolResult::error(format!(
            "wrap_up 完整性审计执行失败：{e:#}；收尾卡未落库，请稍后重试")),
    };

    match outcome {
        AuditOutcome::Recorded { gate, .. } => match gate {
            GateStatus::AllClosed { .. } => {}  // 放行 → 走原有落库逻辑
            GateStatus::OpenGaps { gaps, .. } => {
                let detail = /* gaps 为空兜底文案同 baseline_seal L120-L122 模式 */;
                return ToolResult::error(format!(
                    "完整性审计未通过，不允许出收尾卡。存在 {} 个未闭合缺口：\n{}\n\
                     请按缺口继续出题卡提问 / 用 requirement_write 补条目消化，\
                     消化后再次调用 wrap_up（硬拦截无逃生，客户离场前必须清零缺口）。",
                    gaps.len(), audit_domain::render_gap_list(&gaps)));
            }
            GateStatus::NoAudit => {
                return ToolResult::error("完整性审计未落库，收尾卡未出，请稍后重试");
            }
        },
        AuditOutcome::Skipped { reason } => {
            // 无 open 基线 / 条目为空：interview 项目创建时已预置 open 基线，
            // 实际到达这里的几乎只有"条目为空"= 七维全空白，更不能放行收尾
            return ToolResult::error(format!(
                "完整性审计跳过（{reason}），无法判定收敛条件，收尾卡未落库；\
                 请先用 requirement_write 落条目再尝试 wrap_up"));
        }
    }
}
// …原有落库逻辑不变（放行后正常 insert interview_question_cards）
```

`spec()` description 的 wrap_up 段更新（现 L35-L36 追加闸门语义）：

```
wrap_up=收敛结束卡——仅当七维均已覆盖或客户明示不适用、且连续 3 轮无新信息、
且已出过查漏题卡（『还有什么我该问没问的』）后允许；出卡时工具会先自动跑完整性
审计，未通过会返回缺口清单（拒绝出卡），按清单消化后重试。
```

模块头 `//!` 注释同步：删除「wrap_up 的七维覆盖判据在提示词与 description 双重约束（提示词层行为）」表述，替换为「wrap_up 受审计硬闸门（ADR-020）：工具内联跑 auditor::run_audit，AllClosed 才落卡」。

---

## 调用关系

```
模型调 interview_question(status=wrap_up)
  └─ InterviewQuestion::call
       ├─ ctx.db()/ctx.llm()/ctx.run_id()          （注入校验，未注入 → error）
       ├─ auditor::run_audit(db, llm, …)            [独立上下文 LLM 审计，项目默认模型]
       │    └─ audit_domain::record_audit           （审计记录 + 缺口对账同事务落库——
       │                                              被拒绝的 wrap_up 也留审计存档，可查）
       └─ gate 判定
            ├─ AllClosed → 题卡落库 → ok（card JSON 进 tool_result）
            └─ OpenGaps/Skipped/NoAudit/Err → error（缺口清单/原因进对话，agent 消化后重试）
```

---

## 设计要点

1. **闸门在落库前**：拒绝的 wrap_up 卡不进 interview_question_cards 表也不进 checkpoint 历史——前端队列永远不会出现"被拒的收尾卡"，无需任何读侧过滤；audit 记录本身照常落库（可追溯每次收敛判定的完整度画像）。
2. **与 baseline_seal 同构但文案分叉**：复用 `run_audit` + `render_gap_list` + `GateStatus` 三态处理骨架；错误文案不抽公共包装——两个工具的拒绝语义不同（"基线未闭合" vs "收尾卡未出"），强行抽象是过度设计，10 行级文案块各自内联。
3. **审计 Err 不吞**：LLM 失败转 error 进对话（模型可告知用户或稍后重试），不静默放行也不 fail run——与 ADR-020「硬拦截无逃生」一致：判不了就不放。
4. **Skipped 拒绝而非放行**：`run_audit` 的 Skipped 在 baseline_seal 语义里是"无法判定闭合条件"；在 wrap_up 语境下"条目为空"本质是七维全 blank，放行等于零条目也能体面收尾，必须拒。
5. **纯内存单测兼容**：未注入 db/llm/run_id 时走现有 `ctx.*()` error 路径——wrap_up 在纯内存场景天然被拒，现有无注入测试语义不变。
