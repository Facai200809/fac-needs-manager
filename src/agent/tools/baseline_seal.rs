//! baseline_seal：基线闭合工具（ADR-011/015 修订，单一收口点）
//!
//! 定稿权在人的守卫由前置校验承担：必须存在已提交（submitted）的定稿确认卷
//! （ask_user purpose=baseline_seal 出卷，用户答卷提交），模型凭空调用会被拒绝。
//! 执行流程（审计内联于闭合触发点）：前置校验 → 独立上下文完整性审计 →
//! OpenGaps 阻断并返回缺口清单（覆盖面问题：模型补条目或对缺口发问卷确认——
//! 发问卷是正常流程——后可再次调用）→ AllClosed 则 seal_baseline 事务 →
//! 事务内 UnconfirmedItems 拒绝走确认权交互（NOTIFY seal_blocked 紫色提示卡
//! 引导用户去需求看板确认，模型收固定等待指令）；MissingArtifacts 等其余守卫
//! error 引导模型自行补齐。审计在本 run 落库且 gate=AllClosed 后，runner 收口
//! 审计据此跳过（防重复审计）。

use async_trait::async_trait;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder};
use serde_json::{Value, json};

use crate::agent::auditor::{self, AuditOutcome};
use crate::shared::audit_domain::{self, GateStatus};
use crate::shared::baseline_domain;
use crate::shared::events::{EV_SEAL_BLOCKED, RunEvent, notify_event};
use crate::shared::models::questionnaire_round::{
    Column as RoundColumn, Entity as RoundEntity, RoundPurpose, RoundStatus,
};
use crate::shared::models::requirement::Entity as ReqEntity;

use super::{Tool, ToolContext, ToolResult, ToolSpec};

/// baseline_seal 工具
pub struct BaselineSeal;

#[async_trait]
impl Tool for BaselineSeal {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "baseline_seal".to_string(),
            description: "基线闭合（定稿）。仅当用户已通过定稿确认卷确认定稿后调用（用户提交 \
                ask_user purpose=baseline_seal 的确认卷），无需参数。执行流程：自动先跑一轮完整性 \
                审计（独立上下文），审计不通过则拒绝闭合并返回缺口清单——消化缺口（补条目/ \
                对缺口发问卷确认）后可再次调用；审计通过但条目未全确认时，工具会向用户发出 \
                前往需求确认的提示，你如实汇报并安静等待即可（确认权在人，禁止替用户确认）；\
                审计通过则执行定稿事务（条目流转 + 快照冻结，周期定格）。\
                用户尚未提交确认卷时调用会被拒绝——定稿权在用户。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {}
            }),
        }
    }

    async fn call(&self, _args: Value, ctx: &ToolContext) -> ToolResult {
        let db = match ctx.db() {
            Ok(db) => db,
            Err(e) => return ToolResult::error(e),
        };
        let llm = match ctx.llm() {
            Ok(llm) => llm,
            Err(e) => return ToolResult::error(e),
        };
        let run_id = match ctx.run_id() {
            Ok(id) => id,
            Err(e) => return ToolResult::error(e),
        };

        // 1. 活跃 open 基线
        let baseline = match baseline_domain::active_baseline(db, ctx.project_id).await {
            Ok(Some(b)) => b,
            Ok(None) => return ToolResult::error("当前无 open 基线，无需闭合"),
            Err(e) => return ToolResult::error(format!("查询活跃基线失败: {e}")),
        };

        // 2. 定稿权守卫：存在已提交的定稿确认卷（挂当前基线，最新一卷）
        let confirmed = RoundEntity::find()
            .filter(RoundColumn::ProjectId.eq(ctx.project_id))
            .filter(RoundColumn::Purpose.eq(RoundPurpose::BaselineSeal))
            .filter(RoundColumn::Status.eq(RoundStatus::Submitted))
            .filter(RoundColumn::BaselineId.eq(baseline.id))
            .order_by_desc(RoundColumn::CreatedAt)
            .one(db)
            .await;
        match confirmed {
            Ok(Some(_)) => {}
            Ok(None) => {
                return ToolResult::error(
                    "未找到已提交的定稿确认卷，用户尚未确认定稿，不可闭合；\
                     请先用 ask_user(purpose=\"baseline_seal\") 出定稿确认卷，\
                     用户提交后再调用本工具",
                );
            }
            Err(e) => return ToolResult::error(format!("查询确认卷失败: {e}")),
        }

        // 3. 内联完整性审计（独立上下文，项目默认模型）；不通过阻断并返回缺口清单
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
                    "完整性审计执行失败：{e:#}；基线未闭合，请稍后重试或告知用户"
                ));
            }
        };
        match &outcome {
            AuditOutcome::Skipped { reason } => {
                return ToolResult::error(format!(
                    "完整性审计跳过（{reason}），无法判定闭合条件；基线未闭合"
                ));
            }
            AuditOutcome::Recorded { gate, .. } => match gate {
                GateStatus::AllClosed { .. } => {}
                GateStatus::OpenGaps { gaps, .. } => {
                    // 审计门禁（覆盖面问题，ADR-015 原语义）：缺口清单原样回给模型，
                    // 由模型消化（补条目或对缺口发问卷确认，发问卷是正常流程）后重调；
                    // 不触发 seal_blocked 卡片——卡片只服务 UnconfirmedItems（确认权在人）
                    let detail = if gaps.is_empty() {
                        "完整性审计未全闭合且无未闭合缺口，请补充条目覆盖未闭合维度后重试"
                            .to_string()
                    } else {
                        format!(
                            "存在 {} 个未闭合缺口：\n{}",
                            gaps.len(),
                            audit_domain::render_gap_list(gaps)
                        )
                    };
                    return ToolResult::error(format!(
                        "完整性门禁未通过，基线未闭合。{detail}\n\
                         请消化上述缺口（补条目或对缺口发问卷确认）后再次调用本工具。"
                    ));
                }
                GateStatus::NoAudit => {
                    return ToolResult::error("完整性审计未落库，基线未闭合，请稍后重试");
                }
            },
        }

        // 4. 定稿事务（执行侧守卫兜底：条目全 confirmed / 五类产物登记齐）
        match baseline_domain::seal_baseline(db, ctx.project_id, baseline.id).await {
            Ok(b) => {
                let count = ReqEntity::find()
                    .filter(crate::shared::models::requirement::Column::BaselineId.eq(b.id))
                    .filter(crate::shared::models::requirement::Column::DeletedAt.is_null())
                    .count(db)
                    .await
                    .unwrap_or(0);
                ToolResult::ok(format!(
                    "基线已定稿（v{}，{} 条条目冻结为 baselined），变更周期已闭合；\
                     后续新需求需开新变更周期（baseline_create）。",
                    b.version_no, count
                ))
            }
            Err(crate::shared::baseline_domain::BaselineError::UnconfirmedItems(n)) => {
                // 条目未全确认（确认权在人，ADR-004 修订）：NOTIFY 前端紫色提示卡
                // 引导去需求看板确认；模型收固定等待指令，禁止发问卷/替确认
                if let Err(e) = notify_event(
                    db,
                    &RunEvent {
                        project_id: ctx.project_id,
                        kind: EV_SEAL_BLOCKED.to_string(),
                        payload: json!({ "unconfirmedCount": n }),
                    },
                )
                .await
                {
                    tracing::warn!(error = %e, "seal_blocked 事件投递失败");
                }
                ToolResult::error(
                    "尚有未确认的需求，你没有权限替用户确认，我已向用户发出前往确认提示，\
                     你如实汇报并安静等待即可",
                )
            }
            Err(e) => ToolResult::error(format!(
                "基线未闭合：{e}；请按错误内容补齐后再次调用本工具。"
            )),
        }
    }
}
