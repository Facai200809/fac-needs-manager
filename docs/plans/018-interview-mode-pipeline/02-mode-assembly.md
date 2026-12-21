# 步骤 02：mode 装配——双提示词与双工具集

> 文件：`src/shared/config.rs`、`src/worker/runner.rs`、`src/agent/tools/mod.rs`
> 依赖：[步骤 01](./01-schema-migration.md)（projects.mode 列）

---

## 目标

build_session 按 project.mode 装配系统提示词与工具集：questionnaire 走既有路径零改动，interview 走访谈提示词 + 精简 registry + 短轮次预算。

---

## 模块结构

```
src/shared/config.rs        [改] +interview_max_turns
src/worker/runner.rs        [改] +INTERVIEW_SYSTEM_PROMPT · build_session 签名扩展
src/agent/tools/mod.rs      [改] +ToolRegistry::interview()
```

---

## 核心定义

```rust
// shared/config.rs：[agent] 段新增（配置三处同步：结构体+.env.example/部署文档+ARCHITECTURE.md）
pub struct AgentConfig {
    pub max_turns: u32,              // 既有
    /// interview 模式单 run 轮次预算（片段驱动短 run，默认 6）
    pub interview_max_turns: u32,
}

// worker/runner.rs：访谈版系统提示词（新 const，与 SYSTEM_PROMPT 并列）
const INTERVIEW_SYSTEM_PROMPT: &str = "你是 FDE 现场访谈助手，通过客户经理的提词卡向客户提问，\
    从录音转写片段中提炼结构化需求。\n\
    工作方式：\n\
    1. 消化片段：每轮输入是一段带说话人标签的转写片段。对照你此前出过的题卡\
    （对话历史中的 question_card），把客户的回答对应起来；已回答的信息即时用 \
    requirement_write 落条目（sources 用 fragment kind，标注见消息内 [fragment:id]），\
    条目按『如实记录客户原话』写，不加推断修饰——后续一级交付会对照录音复核。\n\
    2. 出题：每轮用 interview_question 出一张题卡。每轮只主推一个 main；\
    问题必须口语化、浅白，客户不通技术也能听懂，例子内嵌题干\
    （如『这个系统有哪些同事会用呢？比如生产部？人事行政？』）；\
    follow_ups 提供最多两个备用问法。客户正讲到关键处时用 status=listen 不出题。\n\
    3. 采访提纲：你要替客户想到盲区并用客户的语言问出来，七个方向——\
    角色与目标 / 主流程闭环 / 数据与生命周期 / 身份权限 / 集成边界 / \
    运营基础件 / 非功能与发布。空白方向视为待探索，但提问节奏跟随对话，不机械过表。\n\
    4. 说话人：片段中『客户经理(FDE)』标签是你的提问者，其余说话人都是客户方；\
    无角色标注时靠上下文推断（问题句式=FDE，回答=客户）。\n\
    5. 收敛（决策 7）：连续 3 轮片段未产生新条目且未引发新追问，且七个方向\
    均已覆盖或被客户明示不适用时，先出一张查漏题卡（『还有什么我们没聊到、\
    但您觉得我该问没问的？』）；客户确认没有新内容后再出 status=wrap_up 收尾卡。\
    两判据任一不满足即回到常规出题。\n\
    6. 不使用 ask_user / baseline / 产物登记——收口工作由一级交付在后台完成。";

// tools/mod.rs：interview registry（v1 保持不动）
impl ToolRegistry {
    /// interview 模式 registry（ADR-018 决策 2）：移出 ask_user/baseline_seal/
    /// artifact_registry/baseline_create/baseline_query；requirement_write 保留
    /// （open 基线由项目创建时预置，见 04 步骤设计要点 3）
    pub fn interview() -> Self {
        Self::from_list(vec![
            Arc::new(interview_question::InterviewQuestion),
            Arc::new(requirement_write::RequirementWrite),
            Arc::new(requirement_query::RequirementQuery),
            Arc::new(workspace_files::WorkspaceFiles),
        ])
    }
}

// runner.rs：build_session 签名扩展
pub(crate) fn build_session(
    deps: &WorkerDeps,
    project_id: i64,
    mode: &str,                       // [新] 项目 mode
    start_batch: i32,
    prior_answers_digest: Option<String>,
    audit_digest: Option<String>,     // interview 模式恒 None（无审计议程）
) -> Session {
    // mode == "interview"：INTERVIEW_SYSTEM_PROMPT + cfg.agent_config.interview_max_turns
    // mode == "questionnaire"：既有 SYSTEM_PROMPT + cfg.agent_config.max_turns（零改动）
}

// runner.rs Start 分支：查项目 mode 一次，选择 registry
let mode = project_mode(&deps.db, project_id).await?;   // shared 小助手
let registry = if mode == "interview" { ToolRegistry::interview() } else { ToolRegistry::v1() };
```

---

## 调用关系

```
run_one(Start)
  ├─ project_mode(db) ──► mode
  ├─ build_session(deps, mode, ...) ──► SessionConfig{system_prompt, max_turns}
  │     ├─ interview:     INTERVIEW_SYSTEM_PROMPT + interview_max_turns
  │     └─ questionnaire: SYSTEM_PROMPT + max_turns（既有注入不变）
  └─ LoopEngine::new(provider, registry) ──► run
```

---

## 设计要点

1. **interview 模式不注入问卷摘要与审计 digest**：访谈模式没有 ask_user/审计议程，注入只会污染上下文——build_session 内按 mode 短路这两段
2. **interview_max_turns 默认 6**：片段驱动 run 固定三步（消化/落条目/出题）通常 2~4 turn，6 留余量；区别于 questionnaire 的 24/40——短 run 是成本闸门
3. **requirement_write 需要 open 基线**（ADR-013 守卫）：interview 项目在建项目时由 gateway 预置 open 基线（`baseline_domain` 现有入口，见步骤 04），不暴露 baseline_create 给模型——开周期不是模型权
4. **双提示词共享词汇**：七维名称与 `audit_domain::AUDIT_DIMENSIONS` 字面一致（对齐既有提示词惯例），后续审计报告可对读
