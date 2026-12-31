//! baseline_query：基线查询（活跃 / 全量带进度，ADR-013）
//!
//! 只读工具；scope=active 无 open 基线时返回引导文本（模型据此判断是否新开周期）。

use async_trait::async_trait;
use serde_json::json;

use crate::shared::baseline_domain;

use super::{Tool, ToolContext, ToolResult, ToolSpec};

/// baseline_query 工具
pub struct BaselineQuery;

#[async_trait]
impl Tool for BaselineQuery {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "baseline_query".to_string(),
            description: "查询需求基线。scope=active（缺省）只看当前 open 基线（含未确认条目数，\
                判断能否定稿/是否需要新开周期）；scope=all 看全部历史基线（含变更登记明细）。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "scope": {
                        "type": "string",
                        "enum": ["active", "all"],
                        "description": "查询范围，缺省 active"
                    }
                }
            }),
        }
    }

    async fn call(&self, args: serde_json::Value, ctx: &ToolContext) -> ToolResult {
        let db = match ctx.db() {
            Ok(db) => db,
            Err(e) => return ToolResult::error(e),
        };
        let scope = args
            .get("scope")
            .and_then(|v| v.as_str())
            .unwrap_or("active");
        match scope {
            "active" => match baseline_domain::active_baseline(db, ctx.project_id).await {
                Ok(Some(b)) => {
                    let pending = match baseline_domain::pending_count(db, ctx.project_id).await {
                        Ok(p) => p,
                        Err(e) => return ToolResult::error(format!("查询未确认条目数失败: {e}")),
                    };
                    ToolResult::ok(super::baseline_create::json_string(&json!({
                        "id": b.id,
                        "versionNo": b.version_no,
                        "status": b.status.as_str(),
                        "pendingCount": pending,
                    })))
                }
                Ok(None) => ToolResult::ok(
                    "当前无 open 基线。若用户确认要变更需求，可调用 baseline_create 开新周期。",
                ),
                Err(e) => ToolResult::error(format!("查询基线失败: {e}")),
            },
            "all" => match baseline_domain::list_with_progress(db, ctx.project_id).await {
                Ok(rows) => {
                    let arr: Vec<serde_json::Value> = rows
                        .iter()
                        .map(|b| {
                            json!({
                                "id": b.id,
                                "versionNo": b.version_no,
                                "status": b.status,
                                "pendingCount": b.pending_count,
                                "items": b.items,
                            })
                        })
                        .collect();
                    ToolResult::ok(super::baseline_create::json_string(&json!(arr)))
                }
                Err(e) => ToolResult::error(format!("查询基线列表失败: {e}")),
            },
            other => ToolResult::error(format!("未知 scope: {other}（可选 active / all）")),
        }
    }
}
