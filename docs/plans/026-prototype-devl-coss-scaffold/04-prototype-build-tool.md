# 步骤 04：prototype_build 工具与构建执行体

> 文件：`src/agent/prototype_support.rs`（新增）、`src/agent/tools/prototype_build.rs`（新增）、`src/agent/tools/mod.rs`（ToolContext 扩展 + registry 注册）、`src/agent/loop_engine.rs`（注入位）
> 依赖：[步骤 02](./02-config-and-rules.md)（配置段）

---

## 目标

agent 获得构建回环能力：跑 `npm run build`、拿编译报错、迭代修复——TSX 形态下的质量闸门（ADR-024 决策 4）。

---

## 模块结构

```
src/agent/
├── prototype_support.rs       ← npm_exec / run_build / ensure_node_modules（受控执行体，worker 复用）
├── tools/
│   ├── mod.rs                 ← PrototypeBuildCfg + ToolContext.prototype_build + prototype() 双件
│   └── prototype_build.rs     ← 工具本体
└── loop_engine.rs             ← with_prototype_build 注入位
```

---

## 核心定义

```rust
//! prototype_support.rs：npm 子进程受控执行体（ADR-024 决策 4）
//! 命令固定、cwd 钉死、模型零传参——无注入面；domain-extra-rule §2 登记豁免的
//! 唯一 agent 侧发起口。

/// 构建配置（runner 从 AppConfig.prototype 提炼注入；单测可注入假 npm 脚本）
#[derive(Clone, Debug)]
pub struct PrototypeBuildCfg {
    pub npm_path: String,
    pub build_timeout_secs: u64,
}

/// 受控 npm 执行：cwd 钉死、超时杀进程（kill 后回收）、返回 stdout+stderr 合并尾部
pub async fn npm_exec(
    cwd: &Path, args: &[&str], cfg: &PrototypeBuildCfg,
) -> anyhow::Result<String> {
    // tokio::process::Command::new(&cfg.npm_path).args(args).current_dir(cwd)
    //   .output() 包 tokio::time::timeout(cfg.build_timeout_secs)
    // 超时 → bail!("构建超时（{}s）", ...)

/// 跑构建：成功返回输出尾部（模型留痕），失败返回 Err（报错尾部 ≤6000 字符防上下文爆炸）
pub async fn run_build(cwd: &Path, cfg: &PrototypeBuildCfg) -> anyhow::Result<String> {
    // npm_exec(cwd, ["run", "build"], cfg)
    //   status.success → Ok(tail(output, 6000))
    //   else → bail!(tail(stderr 合并 stdout, 6000))
}

//! tools/mod.rs 扩展（沿 db/llm 的 Option 注入先例）：
pub struct ToolContext {
    ...
    /// 构建配置（prototype_build 用；None = 未注入，工具返回 error 结果——纯内存单测场景）
    pub prototype_build: Option<PrototypeBuildCfg>,
}
impl ToolContext {
    pub fn prototype_build(&self) -> Result<&PrototypeBuildCfg, String> { /* 同 db() 惯例 */ }
}

//! tools/prototype_build.rs：
pub struct PrototypeBuild;
#[async_trait]
impl Tool for PrototypeBuild {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "prototype_build".into(),
            description: "构建原型工程（tsc+vite）。返回编译报错时修复后重跑；\
                          构建通过即可收口。无参数。".into(),
            input_schema: json!({ "type": "object", "properties": {} }),
        }
    }
    async fn call(&self, _args: Value, ctx: &ToolContext) -> ToolResult {
        // cfg = ctx.prototype_build()?（未注入 → error 结果，同 db 类工具惯例）
        // cwd = ctx.workspace.join("prototype_work")
        // run_build(cwd, cfg) → Ok: ToolResult::ok("构建成功\n<输出尾部>")
        //                        Err: ToolResult::error(报错尾部)
    }
}

// ToolRegistry::prototype()：workspace_files + prototype_build 双件（登记职责注释更新）
// LoopEngine::with_prototype_build(cfg: PrototypeBuildCfg) → ctx 构造时注入
```

---

## 调用关系

```
模型 → tool_call(prototype_build) → LoopEngine → ToolContext
   → PrototypeBuild.call → prototype_support::run_build
      → npm run build（cwd=workspace/{pid}/prototype_work）
   成功 → ToolResult::ok（模型收口）
   失败 → ToolResult::error(报错尾部) → 模型修复 → 重跑（回环）

runner（步骤 06 收口）→ prototype_support::run_build（同一执行体，保 dist 新鲜）
```

---

## 设计要点

1. **执行体在 agent 层**：工具在 agent、runner 收口也要构建——worker→agent 合法依赖，放 agent 层两处共用；放 worker 则 agent 工具违反依赖红线
2. **模型零传参**：命令固定 `npm run build`、cwd 由 ctx.workspace 派生——模型唯一可控的是"什么时候调"，无命令注入面
3. **报错尾部截断**：TS 首轮报错动辄上百条，≤6000 字符尾部保护上下文；is_error 语义让模型自然进入修复循环
4. **Option 注入沿旧例**：与 db/llm 同款——未注入返回可行动 error，纯内存单测不需要假 npm 也能跑 registry 相关测试
