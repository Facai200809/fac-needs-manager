# 步骤 4：Agent 基线体系四工具 + ToolContext 注入 DB

> 文件：`src/agent/tools/{mod,baseline_create,baseline_query,requirement_query,requirement_write,ask_user}.rs`、`src/agent/loop_engine.rs`、`src/agent/session.rs`、`src/worker/runner.rs`
> 依赖：[步骤 2](./02-baseline-domain.md)、[步骤 3](./03-requirement-domain.md)

---

## 目标

按 ADR-013 注册四个基线体系工具（工具即守卫：领域错误直接转为工具错误结果回模型）；ToolContext 增加 db 句柄；ask_user 增加 `purpose` 参数。

---

## 模块结构

```
src/agent/tools/mod.rs                  [改] ToolContext +db；v1 注册表扩至七件
src/agent/tools/baseline_create.rs      [新]
src/agent/tools/baseline_query.rs       [新]
src/agent/tools/requirement_query.rs    [新]
src/agent/tools/requirement_write.rs    [新]
src/agent/tools/ask_user.rs             [改] args 解析 purpose
src/agent/loop_engine.rs                [改] ToolContext 组装点(:430) 传 db
src/agent/session.rs                    [改] SuspendSnapshot +purpose
src/worker/runner.rs                    [改] ctx 组装透传 db（若 runner 侧再组装）
```

---

## 核心定义

```rust
// ── ToolContext（tools/mod.rs）─────────────────────────────────────────
pub struct ToolContext {
    pub session_id: String,
    pub project_id: i64,
    pub workspace: PathBuf,
    pub batch: usize,
    pub turn: usize,
    pub db: sea_orm::DatabaseConnection,   // [新] 基线体系工具需要库访问
}

// ToolRegistry::v1() 注册表追加：
//   baseline_create / baseline_query / requirement_query / requirement_write

// ── baseline_create.rs ────────────────────────────────────────────────
// input_schema: { reason: string（变更缘由/背景，必填） }
// call: baseline_domain::create_baseline(db, ctx.project_id, reason)
//   Ok  → ok(JSON{baselineId, versionNo, status:"open"})   // content 提示模型：条目写操作现可执行
//   Err(OpenExists) → ok(...) ？？ 否 → error("已有 open 基线…先用 baseline_query 查看进度")
//   其余 Err → error(错误串)

// ── baseline_query.rs ────────────────────────────────────────────────
// input_schema: { scope: "active" | "all"（缺省 active） }
// call: scope=active → active_baseline（None → ok("当前无 open 基线…"，模型据此判断是否新开周期））
//       scope=all    → list_with_progress → JSON 数组[{id,versionNo,status,pendingCount,items:[…]}]

// ── requirement_query.rs ─────────────────────────────────────────────
// input_schema: { requirement_id?: integer, status?: string }   // 二选一：详情 or 列表
// call: requirement_domain::get_requirement / list_requirements
//   输出含 sources 追溯链（quote 客户原话），模型借此核对条目与客户语言一致性

// ── requirement_write.rs ─────────────────────────────────────────────
// input_schema: {
//   op: "add"|"modify"|"retire",
//   requirement_id?: integer（modify/retire 必填）,
//   title?: string, story?: string, acceptance_criteria?: string[]（add/modify 必填）,
//   rationale: string,
//   sources: [{ kind: "message"|"attachment"|"parser_output", ref_id: integer, quote?: string }]
// }
// call: 组装 RequirementPayload → requirement_domain::write_requirement
//   Ok  → ok(JSON{requirementId, status, version, changeOp}) + 文案提示"变更已登记到基线 N"
//   Err(NoOpenBaseline) → error("无 open 基线，条目只读…先 baseline_create（需用户确认变更）")
//   其余 Err → error(错误串)

// ── ask_user.rs（args 扩展）──────────────────────────────────────────
// { questions: [...], purpose?: "ask"|"baseline_seal" }   // 缺省 ask
// purpose 透传 SuspendSnapshot：
// pub struct SuspendSnapshot { pub tool_use_id: String, pub questions: Vec<QuestionDraft>,
//                              pub purpose: RoundPurpose }   // [新]
```

---

## 调用关系

```
LLM tool_call ─► ToolRegistry.get(name) ─► Tool::call(args, ctx{db, project_id, …})
  baseline_create    ─► shared::baseline_domain::create_baseline
  baseline_query     ─► shared::baseline_domain::{active_baseline, list_with_progress}
  requirement_query  ─► shared::requirement_domain::{list_requirements, get_requirement}
  requirement_write  ─► shared::requirement_domain::write_requirement
ask_user(purpose) ─► 挂起 → session SuspendSnapshot(purpose) → worker questionnaire 落轮次（步骤 5）
```

---

## 设计要点

1. **工具即守卫的呈现方式**：领域错误（NoOpenBaseline/OpenExists/UnconfirmedItems）全部转成 `is_error=false` 的**引导性文本**还是 error 结果？——统一用 `error()`：这些是模型越权/误序的信号，error 结果进对话让下一轮模型明确纠偏；成功结果才用 `ok()`
2. **ToolContext 注 db 是唯一扩展点**：工具需要库访问的诉求全部经 ctx 满足，工具内禁止自建连接（与 workspace 派生根同哲学）；组装点仅 loop_engine(:430) 与测试
3. **purpose 不引入新工具**：定稿确认复用 ask_user 挂起通道，问卷双表、前端卡片、Resume decisions 注入全部零改动——只是轮次多一个语义标签
4. **工具 description 写行为契约**：每个工具 description 精炼写"什么时候必须/禁止调用"（如 baseline_create：仅当用户确认要变更且 baseline_query 无 open 基线时调用），提示词负担从系统 prompt 移到工具规格
