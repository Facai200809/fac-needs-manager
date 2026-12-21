//! baseline_create：新开变更周期（ADR-013 工具即守卫）
//!
//! 仅当用户确认要变更且 baseline_query 无 open 基线时才可调用；
//! OpenExists 等领域错误转 error 结果回模型，下一轮明确纠偏。

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::shared::baseline_domain::{self, BaselineError};

use super::{Tool, ToolContext, ToolResult, ToolSpec};

/// baseline_create 工具
pub struct BaselineCreate;

#[async_trait]
impl Tool for BaselineCreate {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "baseline_create".to_string(),
            description: "新开一个需求变更周期（基线）。仅当用户明确确认要变更需求，\
                且 baseline_query(scope=active) 显示当前无 open 基线时才可调用；\
                已有 open 基线时直接在该周期内用 requirement_write 修改条目，禁止重复调用。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "reason": {"type": "string", "description": "开新周期的变更缘由/背景（必填）"}
                },
                "required": ["reason"]
            }),
        }
    }

    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
        let Some(reason) = args.get("reason").and_then(|v| v.as_str()) else {
            return ToolResult::error("缺少必填参数 reason（开新周期的变更缘由）");
        };
        let db = match ctx.db() {
            Ok(db) => db,
            Err(e) => return ToolResult::error(e),
        };
        match baseline_domain::create_baseline(db, ctx.project_id, reason).await {
            Ok(b) => ToolResult::ok(format!(
                "{}\n提示：新变更周期已开启，requirement_write 现可执行；\
                 条目全部确认后可用 ask_user(purpose=\"baseline_seal\") 发起定稿确认卷。",
                json_string(&json!({
                    "baselineId": b.id,
                    "versionNo": b.version_no,
                    "status": b.status.as_str(),
                })),
            )),
            Err(BaselineError::OpenExists) => ToolResult::error(
                "已有进行中的基线（open），定稿后才能开新周期；先用 baseline_query 查看进度",
            ),
            Err(e) => ToolResult::error(format!("创建基线失败: {e}")),
        }
    }
}

/// 紧凑 JSON 字符串（工具结果正文）
pub(super) fn json_string(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_else(|e| format!("{{\"serializeError\": \"{e}\"}}"))
}
