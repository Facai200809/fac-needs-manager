//! ask_user：HITL 挂起工具（唯一挂起点）
//!
//! 返回 suspend 结果，LoopEngine 据此 persist(status=waiting) 并结束本轮；
//! 挂起语义收敛在此工具内，后续确认类工具只扩展 args schema。

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::shared::{audit_domain, baseline_domain};

use super::{Tool, ToolContext, ToolResult, ToolSpec};

/// ask_user 工具
pub struct AskUser;

#[async_trait]
impl Tool for AskUser {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "ask_user".to_string(),
            description: "向用户提问并等待回答。需要澄清需求、请求确认或缺少关键信息时调用。\
                支持一次调用同时提出多个问题（数量不限，按需即可），提问尽量附带快捷选项，能点选就不打字。\
                仅当用户已明确确认要定稿当前基线时，才可置 purpose=\"baseline_seal\" 发起定稿确认卷\
                （用户提交确认卷后，你再调用 baseline_seal 工具执行闭合）。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "purpose": {
                        "type": "string",
                        "enum": ["ask", "baseline_seal"],
                        "description": "本次提问用途，缺省 ask。baseline_seal 仅用于基线定稿确认卷\
                            （用户已明确同意定稿时才可使用）"
                    },
                    "questions": {
                        "type": "array",
                        "description": "要问的问题列表（可一项或多项）",
                        "items": {
                            "type": "object",
                            "properties": {
                                "question_id": {
                                    "type": "string",
                                    "description": "问题唯一标识（如 q1/q2）。用户的结构化答复会引用此 ID；\
                                        不提供时按数组下标（0/1/2…）自动编号"
                                },
                                "text": {"type": "string", "description": "问题文本"},
                                "options": {
                                    "type": "array",
                                    "description": "快捷选项（可选）",
                                    "items": {"type": "string"}
                                },
                                "multi_select": {
                                    "type": "boolean",
                                    "description": "该问题是否允许多选（默认 false）。\
                                        用户可能选多个答案的问题（如需求清单、信息覆盖范围）必须设为 true，\
                                        不要只在问题文本里写\"可多选\""
                                }
                            },
                            "required": ["text"]
                        }
                    }
                },
                "required": ["questions"]
            }),
        }
    }

    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
        // 发起侧定稿提示（ADR-014 修订，软门禁）：判定收口在 baseline_seal 工具
        // （内联审计，判定对象永远是当轮条目集），发起侧只附加提示不拦截出卷——
        // 用旧审计硬拒会制造"出卷挂起→审计永不刷新→重出卷再被拒"的活锁。
        // 无 open 基线是事实性错误，仍拒绝。
        let mut summary = render_questions(&args);
        if args.get("purpose").and_then(|v| v.as_str()) == Some("baseline_seal") {
            let db = match ctx.db() {
                Ok(db) => db,
                Err(e) => return ToolResult::error(e),
            };
            let baseline = match baseline_domain::active_baseline(db, ctx.project_id).await {
                Ok(Some(b)) => b,
                Ok(None) => {
                    return ToolResult::error("当前无 open 基线，无需发起定稿确认");
                }
                Err(e) => return ToolResult::error(format!("查询活跃基线失败: {e}")),
            };
            match audit_domain::gate_status(db, ctx.project_id, baseline.id).await {
                Ok(audit_domain::GateStatus::AllClosed { .. }) => {}
                Ok(audit_domain::GateStatus::OpenGaps {
                    gaps, closed_count, ..
                }) => {
                    let detail = if gaps.is_empty() {
                        format!(
                            "最近审计 {closed_count}/7 维闭合，未闭合维度缺条目证据，\
                             建议先补齐条目再发起定稿确认"
                        )
                    } else {
                        format!(
                            "最近审计 {closed_count}/7 维闭合，尚有 {} 个未闭合缺口，\
                             建议优先消化缺口：\n{}",
                            gaps.len(),
                            audit_domain::render_gap_list(&gaps)
                        )
                    };
                    summary.push_str(&format!(
                        "\n（完整性提示：{detail}。闭合时以 baseline_seal 工具执行，\
                         工具会先自动重跑审计后判定。）"
                    ));
                }
                Ok(audit_domain::GateStatus::NoAudit) => {
                    summary.push_str(
                        "\n（完整性提示：当前基线尚无完整性审计记录。闭合时以 \
                         baseline_seal 工具执行，工具会先自动跑审计后判定。）",
                    );
                }
                Err(_) => {}
            }
        }

        // 不执行任何业务动作：返回 suspend 结果，正文为问题摘要（SSE 透出给前端）
        ToolResult::suspend(summary)
    }
}

/// 渲染问题列表为人读文本
fn render_questions(args: &Value) -> String {
    let Some(questions) = args.get("questions").and_then(|q| q.as_array()) else {
        return "（问题格式异常）".to_string();
    };
    let mut out = String::new();
    for q in questions {
        let text = q
            .get("text")
            .and_then(|t| t.as_str())
            .unwrap_or("(未提供问题文本)");
        out.push_str("• ");
        out.push_str(text);
        if q.get("multi_select").and_then(|m| m.as_bool()) == Some(true) {
            out.push_str("（可多选）");
        }
        if let Some(options) = q.get("options").and_then(|o| o.as_array()) {
            let opts: Vec<String> = options
                .iter()
                .filter_map(|o| o.as_str().map(|s| s.to_string()))
                .collect();
            if !opts.is_empty() {
                out.push_str("（选项：");
                out.push_str(&opts.join(" / "));
                out.push('）');
            }
        }
        out.push('\n');
    }
    out
}
