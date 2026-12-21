//! workspace_files：写产物 / 读文件 / 列目录（全部经 WorkspaceFs，唯一 fs 出口）

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{Tool, ToolContext, ToolResult, ToolSpec};
use crate::shared::workspace_fs::WorkspaceFs;

/// 工作空间文件工具
pub struct WorkspaceFiles;

#[async_trait]
impl Tool for WorkspaceFiles {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "workspace_files".to_string(),
            description: "对项目工作空间做文件操作。action: write（写文本产物）/ read（读文件）\
                / list（列出全部文件）。路径一律为相对路径。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["write", "read", "list"]},
                    "path": {"type": "string", "description": "write/read 必填的相对路径"},
                    "content": {"type": "string", "description": "write 必填的文件内容"}
                },
                "required": ["action"]
            }),
        }
    }

    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
        let ws = WorkspaceFs::from_project_root(ctx.workspace.clone());
        let Some(action) = args.get("action").and_then(|v| v.as_str()) else {
            return ToolResult::error("缺少参数 action");
        };
        match action {
            "write" => {
                let path = args.get("path").and_then(|v| v.as_str());
                let content = args.get("content").and_then(|v| v.as_str());
                let (Some(path), Some(content)) = (path, content) else {
                    return ToolResult::error("write 需要 path 与 content 参数");
                };
                match ws.write(path, content.as_bytes()).await {
                    Ok(abs) => ToolResult::ok(format!("已写入 {path}（{}）", abs.display())),
                    Err(e) => ToolResult::error(format!("写入 {path} 失败: {e}")),
                }
            }
            "read" => {
                let Some(path) = args.get("path").and_then(|v| v.as_str()) else {
                    return ToolResult::error("read 需要 path 参数");
                };
                match ws.read(path).await {
                    Ok(bytes) => match String::from_utf8(bytes) {
                        Ok(text) => ToolResult::ok(text),
                        Err(_) => ToolResult::error(format!("{path} 不是 UTF-8 文本文件")),
                    },
                    Err(e) => ToolResult::error(format!("读取 {path} 失败: {e}")),
                }
            }
            "list" => match ws.list().await {
                Ok(entries) => {
                    let lines: Vec<String> = entries
                        .iter()
                        .map(|e| {
                            if e.is_dir {
                                format!("{}/", e.path)
                            } else {
                                format!("{}\t{} bytes", e.path, e.size)
                            }
                        })
                        .collect();
                    ToolResult::ok(if lines.is_empty() {
                        "工作空间为空".to_string()
                    } else {
                        lines.join("\n")
                    })
                }
                Err(e) => ToolResult::error(format!("列目录失败: {e}")),
            },
            other => ToolResult::error(format!("未知 action: {other}")),
        }
    }
}
