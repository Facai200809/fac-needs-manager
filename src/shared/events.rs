//! SSE 事件通道统一出口：worker（run 生命周期 + 问卷）与 gateway（问卷提交）共用。
//! 通道语义见 ADR-007（PG LISTEN/NOTIFY fde_events）。

use sea_orm::ConnectionTrait;
use serde::Serialize;
use serde_json::Value;

/// run 开始
pub const EV_RUN_STARTED: &str = "run_started";
/// Agent 文本增量
pub const EV_AGENT_DELTA: &str = "agent_delta";
/// Agent HITL 挂起
pub const EV_AGENT_SUSPENDED: &str = "agent_suspended";
/// run 正常收口
pub const EV_RUN_FINISHED: &str = "run_finished";
/// run 失败
pub const EV_RUN_FAILED: &str = "run_failed";
/// 问卷变更（出卷/提交/取代/作废），ADR-009
pub const EV_QUESTIONNAIRE_UPDATED: &str = "questionnaire_updated";
/// 基线定稿（周期定格，ADR-011）：payload { baselineId, versionNo, sealedAt }
pub const EV_BASELINE_SEALED: &str = "baseline_sealed";
/// 产物登记/覆盖（ADR-012）：payload { artifactId, artifactType, typeLabel, baselineId,
/// versionNo, fileName, relativePath, updatedAt, action: "registered"|"overwritten" }
pub const EV_ARTIFACT_UPDATED: &str = "artifact_updated";
/// 需求条目变更（用户确认/回退/废弃动作，ADR-004 修订）：payload { requirementId,
/// originId, status, version, baselineId }；SSE 驱动看板三列与提示卡即时刷新
pub const EV_REQUIREMENT_UPDATED: &str = "requirement_updated";
/// 完整性审计完成（ADR-015）：payload { auditId, closedCount, gapCount,
/// gate: "all_closed"|"open_gaps"|"no_audit" }；batch 收口审计落库后 NOTIFY
pub const EV_AUDIT_COMPLETED: &str = "audit_completed";
/// 基线定稿阻断（确认权在人）：baseline_seal 审计通过但 seal 事务守卫拒绝
/// UnconfirmedItems 时由工具 NOTIFY，payload { unconfirmedCount }；前端对话页
/// 渲染"前往需求管理确认需求"提示卡，模型侧只收固定等待指令（禁止自行发问卷/
/// 替用户确认）。审计 OpenGaps 是覆盖面问题，走缺口清单，不触发本事件。
pub const EV_SEAL_BLOCKED: &str = "seal_blocked";
/// 题卡变化信号（ADR-018 决策 5 单通道修订）：无 payload，客户端收到后重拉
/// GET /interview/questions。出卡/闭合/回填共用；数据一律 GET 单真源
pub const EV_QUESTION_CARDS_CHANGED: &str = "question_cards_changed";

/// NOTIFY 事件信封（<8000B，经 PG LISTEN fde_events 扇出到 gateway SSE）
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RunEvent {
    pub project_id: i64,
    pub kind: String,
    pub payload: Value,
}

/// 事件投递：pg_notify('fde_events', 信封)
///
/// 调用点 inline await（单条 SQL，毫秒级）。禁止改回 tokio::spawn 后台投递：
/// spawn 与紧随其后的查询并发交错会间歇性打坏 PG 协议流（实测 08P01
/// "insufficient data left in message"，见 interview_answer 闭合路径排查）。
pub async fn notify_event(db: &sea_orm::DatabaseConnection, ev: &RunEvent) -> anyhow::Result<()> {
    let payload = serde_json::to_string(ev)?;
    if payload.len() >= 8000 {
        tracing::warn!(project_id = ev.project_id, kind = %ev.kind, "事件信封超限，截断投递");
    }
    let stmt = sea_orm::Statement::from_sql_and_values(
        sea_orm::DatabaseBackend::Postgres,
        "SELECT pg_notify('fde_events', $1)",
        [payload.into()],
    );
    db.execute_raw(stmt)
        .await
        .map(|_| ())
        .map_err(|e| anyhow::anyhow!(e))?;
    Ok(())
}

/// 问卷轮次变更统一出口（gateway / worker / agent 工具共用，ADR-017 下沉自
/// worker 私有实现——闭合条目的写入口已有 gateway 提交与 questionnaire_answer
/// 工具两处，NOTIFY 不允许各处复制 payload 结构）。
/// payload = { roundId, status, progress: { answered, total } }（前端按轮增量刷新）
pub async fn notify_questionnaire_round(
    db: &sea_orm::DatabaseConnection,
    project_id: i64,
    round_id: i64,
    status: &str,
    answered: i64,
    total: i64,
) -> anyhow::Result<()> {
    notify_event(
        db,
        &RunEvent {
            project_id,
            kind: EV_QUESTIONNAIRE_UPDATED.to_string(),
            payload: serde_json::json!({
                "roundId": round_id,
                "status": status,
                "progress": { "answered": answered, "total": total },
            }),
        },
    )
    .await
}
