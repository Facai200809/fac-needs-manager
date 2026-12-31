//! prototype_build：原型工程构建工具（ADR-024 决策 4，TSX 形态的质量闸门）
//!
//! 命令固定 `npm run build`、cwd 钉死 prototype_work——模型唯一可控的是"什么时候调"，
//! 无命令注入面。构建失败返回 error 结果（报错尾部），模型修复后重跑形成回环。

use async_trait::async_trait;
use serde_json::{Value, json};

use super::{Tool, ToolContext, ToolResult, ToolSpec};
use crate::agent::prototype_prompt::PROTOTYPE_WORK_DIR;
use crate::agent::prototype_support::run_build;

/// 原型构建工具
pub struct PrototypeBuild;

#[async_trait]
impl Tool for PrototypeBuild {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "prototype_build".into(),
            description: "构建原型工程（tsc+vite）。返回编译报错时修复后重跑；\
                          构建通过即可收口。无参数。"
                .into(),
            input_schema: json!({ "type": "object", "properties": {} }),
        }
    }

    async fn call(&self, _args: Value, ctx: &ToolContext) -> ToolResult {
        let cfg = match ctx.prototype_build() {
            Ok(cfg) => cfg,
            Err(e) => return ToolResult::error(e),
        };
        let cwd = ctx.workspace.join(PROTOTYPE_WORK_DIR);
        match run_build(&cwd, cfg).await {
            Ok(output) => ToolResult::ok(format!("构建成功\n{output}")),
            Err(e) => ToolResult::error(format!(
                "构建失败，修复编译报错后重跑 prototype_build：\n{e}"
            )),
        }
    }
}
