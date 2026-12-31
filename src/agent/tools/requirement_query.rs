//! requirement_query：需求条目查询（详情含溯源 / 列表，ADR-013）
//!
//! 只读工具；输出含 sources 追溯链（quote 客户原话），模型借此核对条目与客户语言一致性。
//! 列表 scope = active 基线条目集（领域服务透传，工具侧零业务逻辑）。

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::shared::models::requirement::RequirementStatus;
use crate::shared::requirement_domain;

use super::{Tool, ToolContext, ToolResult, ToolSpec};

/// requirement_query 工具
pub struct RequirementQuery;

#[async_trait]
impl Tool for RequirementQuery {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "requirement_query".to_string(),
            description: "查询需求条目。带 requirement_id 看单条详情（含溯源 sources，\
                客户原话 quote）；不带则看条目列表（当前周期条目集，可用 status 过滤：\
                drafted/confirmed/baselined）。已停用条目不出现在结果中。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "requirement_id": {"type": "integer", "description": "条目 ID（提供时返回详情）"},
                    "status": {"type": "string", "description": "按状态过滤（仅列表模式生效）：drafted | confirmed | baselined"}
                }
            }),
        }
    }

    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
        let db = match ctx.db() {
            Ok(db) => db,
            Err(e) => return ToolResult::error(e),
        };

        // 详情模式：requirement_id 优先
        if let Some(id) = args.get("requirement_id").and_then(|v| v.as_i64()) {
            return match requirement_domain::get_requirement(db, ctx.project_id, id).await {
                Ok((r, sources)) => ToolResult::ok(super::baseline_create::json_string(&json!({
                    "id": r.id,
                    "title": r.title,
                    "story": r.story,
                    "acceptanceCriteria": r.acceptance_criteria,
                    "status": r.status.as_str(),
                    "version": r.version,
                    "baselineId": r.baseline_id,
                    "originId": r.origin_id,
                    "sources": sources.iter().map(|s| json!({
                        "kind": s.kind.as_str(),
                        "refId": s.ref_id,
                        "quote": s.quote,
                    })).collect::<Vec<_>>(),
                }))),
                Err(e) => ToolResult::error(format!("{e}")),
            };
        }

        // 列表模式：可选 status 过滤（三态枚举 serde snake_case 校验）
        let status = match args.get("status").and_then(|v| v.as_str()) {
            None => None,
            Some(s) => match serde_json::from_str::<RequirementStatus>(s) {
                Ok(st) => Some(st),
                Err(_) => {
                    return ToolResult::error(format!(
                        "未知 status: {s}（可选 drafted/confirmed/baselined）"
                    ));
                }
            },
        };
        match requirement_domain::list_active_requirements(db, ctx.project_id, status).await {
            Ok(rows) => {
                let arr: Vec<Value> = rows
                    .iter()
                    .map(|r| {
                        json!({
                            "id": r.id,
                            "title": r.title,
                            "status": r.status.as_str(),
                            "version": r.version,
                        })
                    })
                    .collect();
                ToolResult::ok(super::baseline_create::json_string(&json!(arr)))
            }
            Err(e) => ToolResult::error(format!("{e}")),
        }
    }
}
