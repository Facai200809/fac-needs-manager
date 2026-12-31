//! interview_answer：题卡闭合工具（ADR-018 闭合机制修订）
//!
//! 模型判断最新片段已能回答某张未闭合题卡时调用，答案摘要落库（表内真实状态，
//! answered 不再是读侧推导）。整批校验全过才落库（全有或全无，避免半闭合态）；
//! 终态拒绝对模型友好：不可闭合原因直接进 error 文本，模型可自行换目标或放弃。
//! 闭合后 NOTIFY（EV_QUESTION_CARDS_CHANGED 无 payload 信号，客户端重拉 GET）。

use async_trait::async_trait;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::{Value, json};

use crate::shared::models::base::now_millis;
use crate::shared::models::interview_question_card::{
    ActiveModel as CardActive, CardStatus, Column as CardColumn, Entity as CardEntity,
};

use super::{Tool, ToolContext, ToolResult, ToolSpec};

/// interview_answer 工具
pub struct InterviewAnswer;

/// 解析 answers 入参（cardId 整数 + answer 非空字符串）
fn parse_answers(args: &Value) -> Result<Vec<(i64, String)>, String> {
    let arr = args
        .get("answers")
        .and_then(|v| v.as_array())
        .ok_or("answers 必须是非空数组")?;
    if arr.is_empty() {
        return Err("answers 必须至少包含一条".to_string());
    }
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let card_id = item
            .get("cardId")
            .and_then(|v| v.as_i64())
            .filter(|&id| id > 0)
            .ok_or(format!("answers[{i}] 缺 cardId（须为上下文摘要中的卡 id）"))?;
        let answer = item
            .get("answer")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or(format!("answers[{i}] 缺 answer（答案摘要必填，不得留空）"))?;
        out.push((card_id, answer.to_string()));
    }
    Ok(out)
}

#[async_trait]
impl Tool for InterviewAnswer {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "interview_answer".to_string(),
            description: "闭合未回答的题卡。当最新片段已能回答上下文注入的某张未闭合题卡时\
                调用，避免同一问题反复出卡。answer 为答案摘要，必填非空、须直接来自输入\
                内容，不得臆造；仅未闭合的 ask 卡可闭合，闭合不可撤销。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "answers": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "cardId": { "type": "integer" },
                                "answer": { "type": "string" }
                            },
                            "required": ["cardId", "answer"]
                        },
                        "description": "待闭合题卡与答案摘要（答案须来自输入内容）"
                    }
                },
                "required": ["answers"]
            }),
        }
    }

    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
        let db = match ctx.db() {
            Ok(db) => db,
            Err(e) => return ToolResult::error(e),
        };
        let answers = match parse_answers(&args) {
            Ok(a) => a,
            Err(e) => return ToolResult::error(e),
        };
        if let Ok(run_id) = ctx.run_id() {
            tracing::info!(
                project_id = ctx.project_id,
                run_id,
                count = answers.len(),
                "模型闭合访谈题卡"
            );
        }

        // 整批校验：任一卡不可闭合则整批拒绝（防半闭合态）
        let mut rows = Vec::with_capacity(answers.len());
        let mut problems = Vec::new();
        for (idx, (card_id, _)) in answers.iter().enumerate() {
            let row = CardEntity::find_by_id(*card_id)
                .filter(CardColumn::ProjectId.eq(ctx.project_id))
                .one(db)
                .await;
            match row {
                Ok(Some(row)) if row.status == CardStatus::Ask => rows.push((idx, row)),
                Ok(Some(row)) => problems.push(format!(
                    "answers[{idx}] cardId={card_id} 不可闭合（当前状态 {}）",
                    row.status.as_str()
                )),
                Ok(None) => problems.push(format!(
                    "answers[{idx}] cardId={card_id} 不存在（cardId 须来自未闭合题卡摘要）"
                )),
                Err(e) => problems.push(format!("answers[{idx}] 查询失败: {e}")),
            }
        }
        if !problems.is_empty() {
            return ToolResult::error(format!("闭合被拒绝：{}", problems.join("；")));
        }

        // 逐张落库（status=answered + 答案摘要）
        let total = answers.len();
        let mut closed = 0usize;
        for ((_, row), (_, answer)) in rows.into_iter().zip(answers) {
            let upd = CardActive {
                id: Set(row.id),
                status: Set(CardStatus::Answered),
                answer_summary: Set(Some(answer)),
                answered_at: Set(Some(now_millis())),
                ..Default::default()
            }
            .update(db)
            .await;
            match upd {
                Ok(_) => {
                    closed += 1;
                    // 闭合 NOTIFY：无 payload 信号事件（ADR-018 决策 5 单通道修订），
                    // 客户端收到后重拉 GET interview/questions；信号允许丢，重连重拉兜底。
                    if let Err(e) = crate::shared::events::notify_event(
                        db,
                        &crate::shared::events::RunEvent {
                            project_id: ctx.project_id,
                            kind: crate::shared::events::EV_QUESTION_CARDS_CHANGED.to_string(),
                            payload: serde_json::json!({}),
                        },
                    )
                    .await
                    {
                        tracing::warn!(card_id = row.id, error = %e, "题卡闭合 NOTIFY 失败（读侧兜底）");
                    }
                }
                Err(e) => {
                    tracing::warn!(card_id = row.id, error = %e, "题卡闭合落库失败");
                    problems.push(format!("cardId={} 落库失败: {e}", row.id));
                }
            }
        }
        if closed < total {
            return ToolResult::error(format!(
                "已闭合 {closed} 张，其余失败：{}",
                problems.join("；")
            ));
        }
        // 剩余未闭合数（模型据此决定是否继续出卡或 listen）
        let remaining = CardEntity::find()
            .filter(CardColumn::ProjectId.eq(ctx.project_id))
            .filter(CardColumn::Status.eq(CardStatus::Ask))
            .all(db)
            .await
            .map(|rows| rows.len())
            .unwrap_or(0);
        ToolResult::ok(format!("已闭合 {closed} 张；剩余 {remaining} 张未闭合"))
    }
}
