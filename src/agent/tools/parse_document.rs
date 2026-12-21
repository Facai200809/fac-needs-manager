//! parse_document：解析上传附件 → ParsedDoc 注入对话
//!
//! 只经 parser 白名单解析，不自碰 fs（domain-extra-rule §2）。

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{Tool, ToolContext, ToolResult, ToolSpec};
use crate::shared::parser;
use crate::shared::workspace_fs::WorkspaceFs;

/// 附件解析工具
pub struct ParseDocument;

#[async_trait]
impl Tool for ParseDocument {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "parse_document".to_string(),
            description: "解析用户上传的附件（xlsx/xls/csv/docx/pdf），返回提取的文本内容。\
                输入相对路径来自上传时的文件位置。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "rel_path": {"type": "string", "description": "项目空间内的相对路径，如 uploads/需求.xlsx"}
                },
                "required": ["rel_path"]
            }),
        }
    }

    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
        let Some(rel_path) = args.get("rel_path").and_then(|v| v.as_str()) else {
            return ToolResult::error("缺少参数 rel_path");
        };
        let ws = WorkspaceFs::from_project_root(ctx.workspace.clone());
        match parser::parse_file(&ws, rel_path).await {
            Ok(doc) => {
                let text = doc.text;
                // 超长截断，防止单文件撑爆上下文
                let truncated = if text.len() > 50_000 {
                    let mut t = text[..50_000].to_string();
                    t.push_str("\n…（内容过长已截断）");
                    t
                } else {
                    text
                };
                ToolResult::ok(format!(
                    "文件 {rel_path} 解析结果：\n{truncated}\n（meta: {}）",
                    doc.meta
                ))
            }
            Err(e) => ToolResult::error(format!("解析 {rel_path} 失败: {e}")),
        }
    }
}
