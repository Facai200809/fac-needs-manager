//! requirement_write：需求条目写工具（add/modify/retire，ADR-013 工具即守卫）
//!
//! 领域内核在 shared::requirement_domain（守卫链 + 自动登记 + 溯源）；
//! 本工具只做参数解析与领域错误到 error 结果的转换（模型越权/误序的信号进对话纠偏）。
//! questionnaire/message 溯源的真实性校验也落在工具层：放行虚假引用 id 等于溯源链造假
//! （"原话可回放"是链路价值所在）。

use async_trait::async_trait;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{Value, json};

use crate::shared::models::chat_message::{Column as MsgColumn, Entity as MsgEntity, MessageRole};
use crate::shared::models::meeting_fragment::{Column as FragmentColumn, Entity as FragmentEntity};
use crate::shared::models::questionnaire_round::{
    Column as RoundColumn, Entity as RoundEntity, RoundStatus,
};
use crate::shared::models::requirement_source::SourceKind;
use crate::shared::requirement_domain::{self, RequirementPayload, SourceRef, WriteError, WriteOp};

use super::{Tool, ToolContext, ToolResult, ToolSpec};

/// requirement_write 工具
pub struct RequirementWrite;

#[async_trait]
impl Tool for RequirementWrite {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "requirement_write".to_string(),
            description: "写需求条目（新增/修改/停用）。仅在存在 open 基线时可用（否则先用 \
                baseline_create 开新周期）。add 起始态为 drafted，条目挂当前 open 基线；\
                不确定的需求不落条目，先发问卷（ask_user）。modify 只针对当前 open 基线内的 \
                drafted/confirmed 条目，confirmed 重开为 drafted 并版本 +1；已归档（baselined）\
                条目不可修改——若需变更已定稿内容，引导用户确认后开新变更周期（baseline_create）。\
                每次写入必须携带变更缘由 rationale 和溯源 sources（至少一条，见 sources.ref_id \
                说明：每种 kind 的 ref_id 语义与获取方式不同，禁止编造猜测），会自动登记到当前变更周期。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "op": {"type": "string", "enum": ["add", "modify", "retire"]},
                    "requirement_id": {"type": "integer", "description": "modify/retire 必填"},
                    "title": {"type": "string", "description": "条目标题（add/modify 必填）"},
                    "story": {"type": "string", "description": "用户故事，作为/想要/以便（add/modify 必填）"},
                    "acceptance_criteria": {
                        "type": "array",
                        "items": {"type": "string"},
                        "description": "Gherkin 验收标准数组（add/modify 必填）"
                    },
                    "rationale": {"type": "string", "description": "变更缘由（必填）"},
                    "sources": {
                        "type": "array",
                        "description": "溯源引用（必填，至少一条）。各 kind 的 ref_id 获取方式：\
                            questionnaire=问卷轮次 id（见对话开头问卷摘要每轮的【问卷轮 id】标注，\
                            或问卷答案 tool_result 中的 roundId 字段）；\
                            message=用户消息 id（对话历史中用户消息的 [msg:id] 前缀标注）；\
                            fragment=访谈片段 id（片段用户消息的 [fragment:id] 标注，ADR-018）；\
                            attachment/parser_output=固定 0（无 id 体系，quote 必须以文件路径开头）",
                        "items": {
                            "type": "object",
                            "properties": {
                                "kind": {"type": "string", "enum": ["message", "attachment", "parser_output", "questionnaire", "fragment"]},
                                "ref_id": {"type": "integer", "description": "溯源对象 ID，按 kind 取值：\
                                    questionnaire=问卷轮次 id；message=用户消息 id（[msg:id] 标注）；\
                                    fragment=访谈片段 id（[fragment:id] 标注）；\
                                    attachment/parser_output=固定 0。禁止编造，拿不到就换 kind"},
                                "quote": {"type": "string", "description": "客户原话摘录；kind=questionnaire 时为答案文本\
                                    （可含 question_key 前缀）；kind=fragment 时为客户原话摘录；\
                                    kind=attachment/parser_output 时必须以文件路径开头\
                                    （如 \"uploads/需求.xlsx：……\"）"}
                            },
                            "required": ["kind", "ref_id"]
                        }
                    }
                },
                "required": ["op", "rationale", "sources"]
            }),
        }
    }

    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
        let db = match ctx.db() {
            Ok(db) => db,
            Err(e) => return ToolResult::error(e),
        };

        // op 与条目内容解析（缺项给出可行动的错误提示）
        let op_str = args.get("op").and_then(|v| v.as_str()).unwrap_or("");
        let requirement_id = args.get("requirement_id").and_then(|v| v.as_i64());
        let (op, need_content) = match op_str {
            "add" => (WriteOp::Add, true),
            "modify" => match requirement_id {
                Some(id) => (WriteOp::Modify { requirement_id: id }, true),
                None => return ToolResult::error("modify 必填 requirement_id"),
            },
            "retire" => match requirement_id {
                Some(id) => (WriteOp::Retire { requirement_id: id }, false),
                None => return ToolResult::error("retire 必填 requirement_id"),
            },
            other => {
                return ToolResult::error(format!("未知 op: {other}（可选 add/modify/retire）"));
            }
        };

        let sources = match parse_sources(args.get("sources")) {
            Ok(s) => s,
            Err(e) => return ToolResult::error(e),
        };
        // 溯源真实性校验（编造防线）：questionnaire 的 ref_id 必须指向本项目已提交的
        // 问卷轮；message 的 ref_id 必须指向本项目真实存在的用户消息（上下文以
        // [msg:id] 标注）。校验失败即 error 结果进对话纠偏，不落库——放行虚假引用
        // 等于溯源链造假（"原话可回放"是链路价值所在）。attachment/parser_output
        // 无 id 体系（ref_id 恒 0，quote 承载文件路径），不做 id 校验。
        for s in &sources {
            let (kind_label, hint, found) = match s.kind {
                SourceKind::Attachment | SourceKind::ParserOutput => continue,
                SourceKind::Questionnaire => (
                    "questionnaire 溯源",
                    "问卷轮次 id 见对话开头问卷摘要每轮的【问卷轮 id】标注，或最近一次问卷答案 \
                     tool_result 中的 roundId 字段；不要猜测数字",
                    RoundEntity::find()
                        .filter(RoundColumn::Id.eq(s.ref_id))
                        .filter(RoundColumn::ProjectId.eq(ctx.project_id))
                        .filter(RoundColumn::Status.eq(RoundStatus::Submitted))
                        .one(db)
                        .await
                        .map(|r| r.is_some()),
                ),
                SourceKind::Message => (
                    "message 溯源",
                    "用户消息 id 见对话历史中用户消息的 [msg:id] 前缀标注；拿不到时可改用 \
                     questionnaire 来源（引用问卷轮）",
                    MsgEntity::find()
                        .filter(MsgColumn::Id.eq(s.ref_id))
                        .filter(MsgColumn::ProjectId.eq(ctx.project_id))
                        .filter(MsgColumn::Role.eq(MessageRole::User))
                        .one(db)
                        .await
                        .map(|r| r.is_some()),
                ),
                SourceKind::Fragment => (
                    "fragment 溯源",
                    "访谈片段 id 见片段用户消息的 [fragment:id] 标注；不要猜测数字",
                    FragmentEntity::find()
                        .filter(FragmentColumn::Id.eq(s.ref_id))
                        .filter(FragmentColumn::ProjectId.eq(ctx.project_id))
                        .one(db)
                        .await
                        .map(|r| r.is_some()),
                ),
            };
            match found {
                Ok(true) => {}
                Ok(false) => {
                    return ToolResult::error(format!(
                        "{kind_label} ref_id {} 无效：必须是本项目真实存在的引用对象。{hint}",
                        s.ref_id
                    ));
                }
                Err(e) => return ToolResult::error(format!("溯源引用校验失败: {e}")),
            }
        }

        let payload = if need_content {
            let (Some(title), Some(story), Some(criteria)) = (
                args.get("title").and_then(|v| v.as_str()),
                args.get("story").and_then(|v| v.as_str()),
                args.get("acceptance_criteria").and_then(|v| v.as_array()),
            ) else {
                return ToolResult::error(
                    "add/modify 必填 title、story、acceptance_criteria（Gherkin 字符串数组）",
                );
            };
            RequirementPayload {
                title: title.to_string(),
                story: story.to_string(),
                acceptance_criteria: json!(criteria),
                rationale: args
                    .get("rationale")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                sources,
            }
        } else {
            // retire 忽略内容载荷，但 rationale/sources 仍强制（变更留痕）
            RequirementPayload {
                title: String::new(),
                story: String::new(),
                acceptance_criteria: Value::Null,
                rationale: args
                    .get("rationale")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                sources,
            }
        };

        match requirement_domain::write_requirement(db, ctx.project_id, op, payload).await {
            Ok(outcome) => {
                let change_op = match op_str {
                    "add" => "add",
                    "modify" => "modify",
                    _ => "retire",
                };
                ToolResult::ok(format!(
                    "{}\n变更已登记到基线 {}。条目确认后可用 ask_user(purpose=\"baseline_seal\") 发起定稿确认卷。",
                    super::baseline_create::json_string(&json!({
                        "requirementId": outcome.requirement.id,
                        "status": outcome.requirement.status.as_str(),
                        "version": outcome.requirement.version,
                        "changeOp": change_op,
                    })),
                    outcome.item.baseline_id,
                ))
            }
            Err(WriteError::NoOpenBaseline) => ToolResult::error(
                "无 open 基线，条目只读；先 baseline_create 开新周期（需用户确认变更）",
            ),
            Err(e) => ToolResult::error(format!("{e}")),
        }
    }
}

/// 解析溯源引用数组（kind 字符串 → 枚举；至少一条）
fn parse_sources(v: Option<&Value>) -> Result<Vec<SourceRef>, String> {
    let Some(arr) = v.and_then(|s| s.as_array()) else {
        return Err("缺少必填参数 sources（溯源引用数组，至少一条）".to_string());
    };
    if arr.is_empty() {
        return Err("sources 不能为空：每条变更必须携带客户原话/附件/问卷来源".to_string());
    }
    let mut out = Vec::with_capacity(arr.len());
    for s in arr {
        let kind_str = s.get("kind").and_then(|k| k.as_str()).unwrap_or("");
        let kind = match kind_str {
            "message" => SourceKind::Message,
            "attachment" => SourceKind::Attachment,
            "parser_output" => SourceKind::ParserOutput,
            "questionnaire" => SourceKind::Questionnaire,
            "fragment" => SourceKind::Fragment,
            other => return Err(format!("未知 source kind: {other}")),
        };
        let Some(ref_id) = s.get("ref_id").and_then(|r| r.as_i64()) else {
            return Err("source.ref_id 必填（消息/附件/解析产物/问卷轮次 ID）".to_string());
        };
        out.push(SourceRef {
            kind,
            ref_id,
            quote: s.get("quote").and_then(|q| q.as_str()).map(str::to_string),
        });
    }
    Ok(out)
}
