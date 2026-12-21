# 步骤 07：interview 模式历史折叠

> 文件：`src/agent/store.rs`（改）或 `src/worker/runner.rs`（改，视恢复入口而定）
> 依赖：[步骤 02](./02-mode-assembly.md)（mode 装配）

---

## 目标

interview 模式下 checkpoint 恢复的全量历史做无 LLM 折叠：保留最近 M 条消息原样，更早的 user 片段消息折叠为一行省略标注——上下文增长被抑制，信息不丢（结论已沉淀至需求条目）。

---

## 模块结构

```
src/agent/（store.rs 恢复路径 或 runner.rs Start 分支，二选一以恢复入口实际代码为准）
```

---

## 核心定义

```rust
// 常量（runner.rs，与提示词/领域常量并列）
/// 折叠保留窗口：最近 M 条消息全量保留
const INTERVIEW_KEEP_RECENT: usize = 20;

/// interview 模式历史折叠（无 LLM；questionnaire 模式不调用）
/// - 只折叠 role=User 且文本以【访谈片段 seq= 开头的消息（片段 turn 渲染模板锚定）
/// - assistant/tool 消息一律保留（题卡 ToolUse/ToolResult 对必须完整——
///   DeepSeek 配对校验与问答闭环都依赖它们，折叠会破坏配对）
pub fn compact_interview_history(history: &mut ConversationHistory, keep_recent: usize) {
    // 1. len <= keep_recent → 原样返回
    // 2. 扫描 [0, len-keep_recent) 区间的 User 片段消息：
    //    全部替换为一条汇总消息："（此前 N 条访谈片段已省略；相关信息已实时沉淀至需求条目，\
    //     可用 requirement_query 查询。已出题卡见后续对话。）"
    // 3. tool 配对完整性自检：折叠不动 assistant/tool 消息，天然不破坏 ToolUse/ToolResult 配对
}

// 接入点：Start 分支 mode == "interview" 时，store 恢复历史后、engine.run 前调用
// （挂载位置以实际恢复代码为准：若恢复在 RunStore::new 内，则在 build_session 返回后折叠）
```

---

## 调用关系

```
run_one(Start, interview)
  ├─ RunStore::new（恢复全量历史）──► session.history
  ├─ compact_interview_history(&mut session.history, 20)   [本步骤]
  └─ engine.run(&mut session, content)
```

---

## 设计要点

1. **无 LLM 截断式折叠**：结论已由 requirement_write 实时沉淀为结构化条目，旧片段原文的价值已被条目承载；提示词引导模型"需要历史细节时用 requirement_query"（步骤 02 提示词第 1 条已含）
2. **只折叠 User 片段消息**：题卡对（assistant ToolUse + tool ToolResult）是问答闭环与 tool 配对校验的生命线，一律保留——这也是折叠安全的结构保证
3. **锚定渲染模板前缀识别片段消息**：`render_fragment_turn` 的固定开头（【访谈片段 seq=）作为识别标记，不引入消息表新列——折叠是运行时行为，不需要持久化"已折叠"状态（每 run 恢复时重新折叠，幂等）
4. **checkpoint 落库不受影响**：折叠只发生在内存 session 构造后，store 落库的仍是全量历史（折叠是读侧视图，不是写侧变换）——红线 §3（checkpoint 与业务同事务）零涉及
