//! questionnaire_answer：问卷条目代答闭合工具（ADR-017 决策 3，双通道之一）
//!
//! 模型判断新输入（如会议内容）已能回答某条待澄清问题时闭合条目，答案来源
//! 标记 meeting（与用户答案可区分，ADR-017 决策 3）。闭合经
//! questionnaire_domain::close_items 单一写入口；round 自动收口后不触发对话
//! 联动（执行者就是当前 run 的模型，上下文天然在场——再拉 Resume/延续 run
//! 是多余的，ADR-017 决策 4 末句）。
//!
//! 终态拒绝对模型友好：close_items 的 Err 文本（哪些 key 已终态）直接作为
//! ToolResult::error 返回，模型可自行换目标或放弃——不加额外前置查询。

use async_trait::async_trait;
use serde_json::Value;

use crate::shared::events::notify_questionnaire_round;
use crate::shared::models::questionnaire_item::ItemStatus;
use crate::shared::questionnaire_domain::{AnswerSource, ItemClosure, round_progress_of};

use super::{Tool, ToolContext, ToolResult, ToolSpec};

/// questionnaire_answer 工具
pub struct QuestionnaireAnswer;

/// 解析 answers 入参（questionKey/answer 逐项非空字符串）
fn parse_answers(args: &Value) -> Result<Vec<(String, String)>, String> {
    let arr = args
        .get("answers")
        .and_then(|v| v.as_array())
        .ok_or("answers 必须是非空数组")?;
    if arr.is_empty() {
        return Err("answers 必须至少包含一条".to_string());
    }
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let key = item
            .get("questionKey")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or(format!("answers[{i}] 缺 questionKey"))?;
        let answer = item
            .get("answer")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or(format!(
                "answers[{i}] 缺 answer（代答必须给出答案，不得留空）"
            ))?;
        out.push((key.to_string(), answer.to_string()));
    }
    Ok(out)
}

#[async_trait]
impl Tool for QuestionnaireAnswer {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "questionnaire_answer".to_string(),
            description: "闭合未回答的问卷条目。当新进来的输入（如会议内容）已能回答某条 \
                待澄清问题时调用，避免重复向用户提问。仅 status=unanswered 的条目可闭合，\
                闭合不可撤销。答案必须直接来自输入内容，不得臆造。"
                .to_string(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "roundId": {
                        "type": "integer",
                        "description": "问卷轮次 id（上下文摘要里每轮都带）"
                    },
                    "answers": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "questionKey": { "type": "string" },
                                "answer": { "type": "string" }
                            },
                            "required": ["questionKey", "answer"]
                        },
                        "description": "待闭合条目与其答案（答案须来自输入内容）"
                    }
                },
                "required": ["roundId", "answers"]
            }),
        }
    }

    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
        let db = match ctx.db() {
            Ok(db) => db,
            Err(e) => return ToolResult::error(e),
        };
        let round_id = match args.get("roundId").and_then(|v| v.as_i64()) {
            Some(id) => id,
            None => return ToolResult::error("roundId 必须是整数（上下文摘要里每轮都带）"),
        };
        let answers = match parse_answers(&args) {
            Ok(a) => a,
            Err(e) => return ToolResult::error(e),
        };
        if let Ok(run_id) = ctx.run_id() {
            tracing::info!(
                project_id = ctx.project_id,
                run_id,
                round_id,
                "模型代答闭合问卷条目"
            );
        }

        let closures: Vec<ItemClosure> = answers
            .into_iter()
            .map(|(question_key, answer)| ItemClosure {
                question_key,
                answer: Some(answer),
                skip: false,
                source: AnswerSource::Meeting,
                display_answer: None,
                note: None,
            })
            .collect();
        let outcome = match crate::shared::questionnaire_domain::close_items(
            db,
            ctx.project_id,
            round_id,
            &closures,
        )
        .await
        {
            Ok(o) => o,
            // 轮次不存在/非 collecting/key 已终态 → 模型可读错误，可换目标重调
            Err(e) => return ToolResult::error(e.to_string()),
        };

        let (answered, total) = round_progress_of(&outcome.items);
        // 闭合后 NOTIFY（新进度；round_closed 时 status=submitted，无 run 联动）
        if let Err(e) = notify_questionnaire_round(
            db,
            ctx.project_id,
            round_id,
            if outcome.round_closed {
                "submitted"
            } else {
                "collecting"
            },
            answered,
            total,
        )
        .await
        {
            tracing::warn!(error = %e, "问卷代答 NOTIFY 失败");
        }

        if outcome.round_closed {
            ToolResult::ok(format!(
                "已闭合 {} 条；该问卷轮已全部闭合（{} 条答案已汇总）",
                outcome.closed_count, total
            ))
        } else {
            let remaining = outcome
                .items
                .iter()
                .filter(|i| i.status == ItemStatus::Unanswered)
                .count();
            ToolResult::ok(format!(
                "已闭合 {} 条；该问卷轮剩余 {} 条未闭合",
                outcome.closed_count, remaining
            ))
        }
    }
}
