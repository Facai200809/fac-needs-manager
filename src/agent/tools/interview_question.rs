//! interview_question：非挂起出题工具（ADR-018 决策 2/5 + 闭合机制修订）
//!
//! ask/listen/wrap_up 三态；题卡 JSON 作为 tool_result content 持久化（问答闭环
//! 靠 checkpoint 历史），状态权威同步写 interview_question_cards 表（行 id 回写
//! 进 JSON 的 id 字段，message_id 由 LoopEngine 落库点回填）；闭合走 interview_answer。
//! wrap_up 受审计硬闸门（ADR-020）：工具内联跑 auditor::run_audit，
//! AllClosed 才落卡；OpenGaps/Skipped/NoAudit/审计 Err 一律拒绝出卡并把缺口
//! 清单返回给模型消化，硬拦截无逃生。闸门在落库前——被拒的收尾卡不进题卡表
//! 不进 checkpoint 历史，审计记录照常落库存档。

use async_trait::async_trait;
use sea_orm::{ActiveModelTrait, Set};
use serde_json::{Value, json};

use crate::agent::auditor::{self, AuditOutcome};
use crate::shared::audit_domain::{self, GateStatus};

use crate::shared::interview_domain::{
    QUESTION_CARD_KIND, QuestionCard, QuestionCardStatus, card_row_new_values,
};
use crate::shared::models::base::next_id;
use crate::shared::models::interview_question_card::ActiveModel as CardActive;

use super::{Tool, ToolContext, ToolResult, ToolSpec};

/// interview_question 工具
pub struct InterviewQuestion;

#[async_trait]
impl Tool for InterviewQuestion {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "interview_question".to_string(),
            description: "出访谈题卡。每张卡一个问题（main 必填，口语化，取材本项目\
                上下文、禁止模板例句；业务事实题可开放问，方案设计题必须提案-确认式\
                设问——给出具体默认方案问『这样您能接受吗』，不把设计决策抛给客户；\
                follow_ups 备用问法≤2）；一轮内可多次调用、每次出一张卡；\
                上下文注入的未闭合题卡由 interview_answer 闭合，已闭合的卡不要重出，\
                无新问题时出 listen 卡。\
                wrap_up=收敛结束卡——仅当七维均已覆盖或客户明示不适用、\
                且连续 3 轮无新信息、且已出过查漏题卡（『还有什么我该问没问的』）后允许；\
                出卡时工具会先自动跑完整性审计，未通过会返回缺口清单（拒绝出卡），\
                按清单消化后重试。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "status": {"type": "string", "enum": ["ask", "listen", "wrap_up"]},
                    "main": {"type": "string"},
                    "follow_ups": {"type": "array", "items": {"type": "string"}, "maxItems": 2}
                },
                "required": ["status"]
            }),
        }
    }

    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
        let status_str = args.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let status = match status_str {
            "ask" => QuestionCardStatus::Ask,
            "listen" => QuestionCardStatus::Listen,
            "wrap_up" => QuestionCardStatus::WrapUp,
            other => {
                return ToolResult::error(format!(
                    "未知 status: {other}（可选 ask/listen/wrap_up）"
                ));
            }
        };
        let main = args
            .get("main")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        // ask 必须有照读主问题；wrap_up 必须有收尾文案；listen 无问题可出
        if matches!(status, QuestionCardStatus::Ask | QuestionCardStatus::WrapUp) && main.is_empty()
        {
            return ToolResult::error(format!(
                "status={status_str} 必填 main 非空（照读主问题/收尾确认文案）"
            ));
        }
        // wrap_up 审计硬闸门（ADR-020，baseline_seal 内联审计同构）：AllClosed 才
        // 放行落卡；Skipped（条目为空=七维全空白）同样拒绝——零条目不能体面收尾。
        // 拒绝的卡绝不进表、不进对话历史，审计记录照常落库（可追溯收敛判定画像）
        if matches!(status, QuestionCardStatus::WrapUp) {
            let llm = match ctx.llm() {
                Ok(llm) => llm,
                Err(e) => return ToolResult::error(e),
            };
            let run_id = match ctx.run_id() {
                Ok(id) => id,
                Err(e) => return ToolResult::error(e),
            };
            let db = match ctx.db() {
                Ok(db) => db,
                Err(e) => return ToolResult::error(e),
            };
            let outcome = match auditor::run_audit(
                db,
                llm,
                ctx.project_id,
                run_id,
                ctx.batch as i32,
                ctx.turn as i32,
            )
            .await
            {
                Ok(outcome) => outcome,
                Err(e) => {
                    return ToolResult::error(format!(
                        "wrap_up 完整性审计执行失败：{e:#}；收尾卡未落库，请稍后重试"
                    ));
                }
            };
            match outcome {
                AuditOutcome::Recorded { gate, .. } => match gate {
                    GateStatus::AllClosed { .. } => {}
                    GateStatus::OpenGaps { gaps, .. } => {
                        let detail = if gaps.is_empty() {
                            "完整性审计未全闭合且无未闭合缺口，请补充条目覆盖未闭合维度后重试"
                                .to_string()
                        } else {
                            format!(
                                "存在 {} 个未闭合缺口：\n{}",
                                gaps.len(),
                                audit_domain::render_gap_list(&gaps)
                            )
                        };
                        return ToolResult::error(format!(
                            "完整性审计未通过，不允许出收尾卡。{detail}\n\
                             请按缺口继续出题卡提问 / 用 requirement_write 补条目消化，\
                             消化后再次调用 wrap_up（硬拦截无逃生，客户离场前必须清零缺口）。"
                        ));
                    }
                    GateStatus::NoAudit => {
                        return ToolResult::error("完整性审计未落库，收尾卡未出，请稍后重试");
                    }
                },
                AuditOutcome::Skipped { reason } => {
                    // interview 项目创建时已预置 open 基线，到达这里几乎只有
                    // "条目为空"= 七维全空白，更不能放行收尾
                    return ToolResult::error(format!(
                        "完整性审计跳过（{reason}），无法判定收敛条件，收尾卡未落库；\
                         请先用 requirement_write 落条目再尝试 wrap_up"
                    ));
                }
            }
        }
        let follow_ups: Vec<String> = args
            .get("follow_ups")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| s.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.trim().to_string())
                    .take(2)
                    .collect()
            })
            .unwrap_or_default();
        let card = QuestionCard {
            kind: QUESTION_CARD_KIND.to_string(),
            id: 0,
            status,
            main,
            follow_ups,
            created_at: crate::shared::models::base::now_millis(),
        };
        // 状态权威写表（闭合机制修订）：行 id 回写进 JSON，闭合工具/NOTIFY 以
        // cardId 引用；db 未注入（纯内存单测）→ error 结果不 panic
        let db = match ctx.db() {
            Ok(db) => db,
            Err(e) => return ToolResult::error(e),
        };
        let (row_status, row_main, row_follow_ups, row_created_at) = card_row_new_values(&card);
        let active = CardActive {
            id: Set(next_id()),
            project_id: Set(ctx.project_id),
            message_id: Set(None),
            batch: Set(Some(ctx.batch as i32)),
            status: Set(row_status),
            main: Set(row_main),
            follow_ups: Set(row_follow_ups),
            answer_summary: Set(None),
            created_at: Set(row_created_at),
            answered_at: Set(None),
        };
        let row = match active.insert(db).await {
            Ok(row) => row,
            Err(e) => return ToolResult::error(format!("题卡落库失败: {e}")),
        };
        let card_with_id = QuestionCard { id: row.id, ..card };
        match serde_json::to_string(&card_with_id) {
            Ok(json_str) => ToolResult::ok(json_str),
            Err(e) => ToolResult::error(format!("题卡序列化失败: {e}")),
        }
    }
}
