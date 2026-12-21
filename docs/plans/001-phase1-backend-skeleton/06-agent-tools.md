# 步骤 06：agent 工具集

> 文件：`src/agent/tools/`
> 依赖：[步骤 03](./03-workspace-fs-parsers.md)、[05](./05-agent-core.md)（可与步骤 07 并行）

---

## 目标

v1 三个工具接入 ToolContext：parse_document（解析器白名单）、workspace 文件操作（经 WorkspaceFs）、ask_user（HITL 挂起点）。

---

## 模块结构

```
src/agent/tools/
├── mod.rs           Tool trait 接口（对齐 fac-ai-rs ToolContext 模式）+ 工具注册表
├── parse_document.rs  解析上传附件 → ParsedDoc 注入对话
├── workspace_files.rs 写产物/读文件（全部经 WorkspaceFs）
└── ask_user.rs      HITL 挂起工具：提问 → run 转 waiting
```

---

## 核心定义

```rust
// mod.rs —— 工具注册表（v1 三件，后续加需求结构化/快照工具）
pub fn registry() -> Vec<Arc<dyn Tool>> { vec![Arc::new(ParseDocument), Arc::new(WorkspaceFiles), Arc::new(AskUser)] }

#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;                       // name/description/input_schema（供 LLM）
    async fn call(&self, args: Json, ctx: &ToolContext) -> ToolResult;
}

pub struct ToolContext {           // 对齐 fac-ai-rs，裁剪后
    pub session_id: String,
    pub project_id: i64,
    pub workspace: PathBuf,          // WorkspaceFs 派生根，工具内禁止自拼路径
    pub batch: usize, pub turn: usize,
}

// ask_user.rs —— 唯一挂起点：返回特殊结果，LoopEngine 据此转 waiting
pub struct AskUser;
impl Tool for AskUser {
    fn spec(&self) -> ToolSpec { /* name: "ask_user", 输入 schema: {questions: [{text, options[]}] } */ }
    async fn call(&self, args: Json, ctx: &ToolContext) -> ToolResult {
        /* 返回 Suspend(SuspendedCall { tool_use_id, tool_name: "ask_user", args })，
           不产生文本结果；LoopEngine 收到后 persist(status=waiting) 并结束本轮 */
    }
}

// parse_document.rs —— 只经 parser 白名单，不自己碰 fs
impl Tool for ParseDocument {
    fn spec(&self) -> ToolSpec { /* 输入 {rel_path}，经 parser::parse_file */ }
    async fn call(&self, args: Json, ctx: &ToolContext) -> ToolResult { /* ... */ }
}
```

---

## 调用关系

```
loop_engine(ToolUse) ─► registry 按 name 分发
   ├─ parse_document ─► parser::parse_file ─► WorkspaceFs::read
   ├─ workspace_files ─► WorkspaceFs（唯一 fs 出口）
   └─ ask_user ─► SuspendedCall → LoopEngine persist(waiting) → worker 结束 job
用户回复 → Resume job → consume_and_replay 把答案作为工具结果重放
```

---

## 设计要点

1. **ask_user 是唯一挂起点**：挂起语义收敛在一个工具内，LoopEngine 不感知具体业务问题格式，后续加确认类工具只扩展 args schema
2. **工具内 fs 一律经 WorkspaceFs**（domain-extra-rule §2）：ToolContext 只发派生根，工具无路径拼接自由度
3. **questions 带快捷选项**：{text, options[]} 结构直接映射前端问题卡的选项按钮，落实"能点选就不打字"

---

## 测试清单（src/test/agent/）

- `tool_dispatch.rs`：注册表按 name 分发 / 未知工具报错
- `ask_user_flow.rs`：ask_user → waiting → 恢复时答案重放为工具结果
- `parse_document_tool.rs`：xlsx 附件全链路（上传→解析→文本入对话）
