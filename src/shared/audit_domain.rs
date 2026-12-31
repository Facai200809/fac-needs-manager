//! 审计领域服务（ADR-015）：审计语义确定性部分的唯一落点
//!
//! 七维常量、审计 JSON 证据规则校验（ADR-015 决策 3 的可判定子集）、
//! 落库与缺口对账（决策 5）、gate 查询（ADR-014 收敛门禁的数据源）、
//! 执行者 digest。提示词/审计者负责"怎么判"，本模块负责
//! "判完的合法性"与"判完之后发生什么"。
//!
//! 审计落库与 gap 对账同事务（domain-extra-rule §3 哲学：状态一致性根）。

use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};
use serde_json::{Value, json};

use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::completeness_audit::{
    self, ActiveModel as AuditActive, Entity as AuditEntity, STATUS_ACTIVE, STATUS_REPLACED,
};
use crate::shared::models::gap_item::{
    self, ActiveModel as GapActive, Entity as GapEntity, STATUS_CLOSED, STATUS_OPEN,
};
use crate::shared::models::requirement::{self, Entity as RequirementEntity};

/// 七维清单（ADR-015 决策 2，静态通用件）
/// (key, 名称, 判定要点) —— key 同时是 dimensions JSON 与 gap_items.dimension 的取值
pub const AUDIT_DIMENSIONS: [(&str, &str, &str); 7] = [
    ("role_goal", "角色与目标", "每类使用者是谁、各要完成什么"),
    ("process_loop", "主流程闭环", "端到端每步有条目覆盖"),
    (
        "data",
        "数据与生命周期",
        "核心实体、来源、权限、保留/归档/删除",
    ),
    (
        "identity",
        "身份权限",
        "账号、认证、找回、停用交接、可见范围",
    ),
    ("integration", "集成边界", "外部对接与\"本期不做\"清单"),
    (
        "ops_basics",
        "运营基础件",
        "导入导出、通知待办、主数据配置、审计日志",
    ),
    (
        "nfr_release",
        "非功能与发布",
        "量化指标、兼容范围、验收口径、试点路径",
    ),
];

/// 维度判定状态（parse 后的强类型形态）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DimensionStatus {
    Closed,
    Partial,
    Blank,
}

impl DimensionStatus {
    /// 数据库/JSON 存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Partial => "partial",
            Self::Blank => "blank",
        }
    }

    /// 白名单解析（命名避开 FromStr::from_str 惯例冲突）
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "closed" => Some(Self::Closed),
            "partial" => Some(Self::Partial),
            "blank" => Some(Self::Blank),
            _ => None,
        }
    }
}

/// 单维审计（parse 后的强类型形态）
#[derive(Debug, Clone)]
pub struct DimensionAudit {
    pub key: &'static str,
    pub status: DimensionStatus,
    pub evidence_ids: Vec<i64>,
    pub gaps: Vec<GapDraft>,
}

/// 缺口草稿（审计者产出，未落库）
#[derive(Debug, Clone)]
pub struct GapDraft {
    pub description: String,
    pub suggestion: String,
}

/// 审计领域错误
#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("维度 key 非法: {0}")]
    UnknownDimension(String),
    #[error("维度 {0} 状态非法: {1}")]
    BadStatus(String, String),
    #[error("审计 JSON 解析失败: {0}")]
    Parse(String),
    #[error("数据库错误: {0}")]
    Db(#[from] sea_orm::DbErr),
}

/// 证据规则确定性校验（ADR-015 决策 3 的可判定子集）：
/// 1. status/key 白名单校验；dimension 数 ≠ 7 或 key 集不全 → Parse 错误（禁止跳维/重复）
/// 2. closed 且 evidence_ids 为空 → 强制降级 Partial（防印象打勾）
///
/// 注意："产物登记不构成覆盖证据"靠 evidence_ids 必须是 requirement 条目 ID 校验——
/// 该校验需要查库，归 [`record_audit`] 在事务内完成（evidence_ids 均存在于
/// requirements 表且挂该基线，否则拒绝整份审计）。
/// "未提及一律 blank / 不做须用户明示"属于语义判断，归提示词 + 窗口②兜底，本模块不校验。
pub fn parse_audit_json(raw: &Value) -> Result<Vec<DimensionAudit>, AuditError> {
    // 容忍顶层为数组或含 dimensions 字段的对象
    let dims_value = match raw {
        Value::Array(_) => raw,
        Value::Object(obj) => obj
            .get("dimensions")
            .ok_or_else(|| AuditError::Parse("缺少 dimensions 字段".to_string()))?,
        _ => return Err(AuditError::Parse("顶层必须是数组或对象".to_string())),
    };
    let arr = dims_value
        .as_array()
        .ok_or_else(|| AuditError::Parse("dimensions 必须是数组".to_string()))?;

    let mut dims = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item
            .as_object()
            .ok_or_else(|| AuditError::Parse("维度项必须是对象".to_string()))?;
        let key = obj
            .get("key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| AuditError::Parse("维度项缺少 key".to_string()))?;
        let def = AUDIT_DIMENSIONS
            .iter()
            .find(|(k, _, _)| *k == key)
            .ok_or_else(|| AuditError::UnknownDimension(key.to_string()))?;
        let status_str = obj
            .get("status")
            .and_then(|v| v.as_str())
            .ok_or_else(|| AuditError::Parse(format!("维度 {key} 缺少 status")))?;
        let mut status = DimensionStatus::parse(status_str)
            .ok_or_else(|| AuditError::BadStatus(key.to_string(), status_str.to_string()))?;

        let evidence_ids: Vec<i64> = match obj.get("evidenceIds") {
            Some(Value::Array(ids)) => ids
                .iter()
                .map(|v| {
                    v.as_i64().ok_or_else(|| {
                        AuditError::Parse(format!("维度 {key} evidenceIds 含非数字项"))
                    })
                })
                .collect::<Result<Vec<i64>, AuditError>>()?,
            _ => Vec::new(),
        };

        // closed 必须挂证据：写不出条目 ID 最多 partial（防印象打勾）
        if status == DimensionStatus::Closed && evidence_ids.is_empty() {
            status = DimensionStatus::Partial;
        }

        // 缺口项严格校验：畸形项不静默丢弃——parse 失败会带着错误文本反馈审计者重试，
        // 畸形输出在当轮被纠正（无 description 的缺口对选题无价值，不能入表）
        let gaps = match obj.get("gaps") {
            Some(Value::Array(gs)) => gs
                .iter()
                .map(|g| {
                    let gobj = g.as_object().ok_or_else(|| {
                        AuditError::Parse(format!("维度 {key} gaps 项必须是对象"))
                    })?;
                    let description = gobj
                        .get("description")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| {
                            AuditError::Parse(format!("维度 {key} gaps 项缺少 description"))
                        })?
                        .to_string();
                    let suggestion = gobj
                        .get("suggestion")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    Ok(GapDraft {
                        description,
                        suggestion,
                    })
                })
                .collect::<Result<Vec<GapDraft>, AuditError>>()?,
            _ => Vec::new(),
        };

        dims.push(DimensionAudit {
            key: def.0,
            status,
            evidence_ids,
            gaps,
        });
    }

    // 禁止跳维/重复：key 集必须恰好覆盖七维全集
    let keys: std::collections::HashSet<&str> = dims.iter().map(|d| d.key).collect();
    let expected: std::collections::HashSet<&str> =
        AUDIT_DIMENSIONS.iter().map(|(k, _, _)| *k).collect();
    if dims.len() != 7 || keys != expected {
        let missing: Vec<&str> = expected.difference(&keys).copied().collect();
        return Err(AuditError::Parse(format!(
            "维度数 {}，缺维/重复: {:?}",
            dims.len(),
            missing
        )));
    }
    Ok(dims)
}

/// Dimensions → 存档 JSON（camelCase，与审计原文契约一致）
fn dims_to_json(dims: &[DimensionAudit]) -> Value {
    Value::Array(
        dims.iter()
            .map(|d| {
                json!({
                    "key": d.key,
                    "status": d.status.as_str(),
                    "evidenceIds": d.evidence_ids,
                    "gaps": d.gaps.iter().map(|g| json!({
                        "description": g.description,
                        "suggestion": g.suggestion,
                    })).collect::<Vec<Value>>(),
                })
            })
            .collect(),
    )
}

/// 落库 + 缺口对账（单事务，domain-extra-rule §3 哲学）：
/// - 证据校验：evidence_ids 必须均存在于 requirements 表（挂该基线、未删），
///   否则拒绝整份审计（封死 artifact id / 编造 id 两条逃逸路径）
/// - 同基线旧 active 记录置 replaced（保留行不删除，溯源资产）
/// - 插入新记录（closed_count 汇总）
/// - gap 对账：新审计中已覆盖（维度转 closed）的 open/asking gap → closed
///   (note="后续审计闭合")；新缺口 → insert open；仍在的 open gap 保持不动
///   （不重置 asking——答案在途，不重复发问）
///
/// 返回新审计记录 id。
#[allow(clippy::too_many_arguments)]
pub async fn record_audit(
    db: &DatabaseConnection,
    project_id: i64,
    baseline_id: Option<i64>,
    run_id: i64,
    batch: i32,
    turn: i32,
    dims: &[DimensionAudit],
    summary: &str,
) -> Result<i64, AuditError> {
    let tx = db.begin().await?;
    let audit_id = record_audit_tx(
        &tx,
        project_id,
        baseline_id,
        run_id,
        batch,
        turn,
        dims,
        summary,
    )
    .await?;
    tx.commit().await?;
    Ok(audit_id)
}

/// record_audit 的事务体（泛型 ConnectionTrait：可复用于外部调用方自持事务）
#[allow(clippy::too_many_arguments)]
async fn record_audit_tx(
    tx: &impl ConnectionTrait,
    project_id: i64,
    baseline_id: Option<i64>,
    run_id: i64,
    batch: i32,
    turn: i32,
    dims: &[DimensionAudit],
    summary: &str,
) -> Result<i64, AuditError> {
    // 证据校验：全部 evidence_ids 必须是本项目、该基线、未删的需求条目
    if let Some(bid) = baseline_id {
        let all_ids: Vec<i64> = dims
            .iter()
            .flat_map(|d| d.evidence_ids.iter().copied())
            .collect();
        if !all_ids.is_empty() {
            let unique: std::collections::HashSet<i64> = all_ids.into_iter().collect();
            let rows = RequirementEntity::find()
                .filter(requirement::Column::ProjectId.eq(project_id))
                .filter(requirement::Column::BaselineId.eq(bid))
                .filter(requirement::Column::DeletedAt.is_null())
                .all(tx)
                .await?;
            let valid: std::collections::HashSet<i64> = rows.iter().map(|r| r.id).collect();
            let invalid: Vec<i64> = unique.difference(&valid).copied().collect();
            if !invalid.is_empty() {
                return Err(AuditError::Parse(format!(
                    "证据条目 ID 不存在于当前基线 requirements 表: {invalid:?}（产物登记不构成覆盖证据）"
                )));
            }
        }
    }

    let now = now_millis();

    // 同基线旧 active 记录置 replaced（保留行：审计历史是溯源资产）
    let mut old_q = AuditEntity::find()
        .filter(completeness_audit::Column::ProjectId.eq(project_id))
        .filter(completeness_audit::Column::Status.eq(STATUS_ACTIVE))
        .to_owned();
    if let Some(bid) = baseline_id {
        old_q = old_q.filter(completeness_audit::Column::BaselineId.eq(bid));
    } else {
        old_q = old_q.filter(completeness_audit::Column::BaselineId.is_null());
    }
    for old in old_q.all(tx).await? {
        AuditActive {
            id: Set(old.id),
            status: Set(STATUS_REPLACED.to_string()),
            ..Default::default()
        }
        .update(tx)
        .await?;
    }

    let closed_count = dims
        .iter()
        .filter(|d| d.status == DimensionStatus::Closed)
        .count() as i32;

    let audit_id = next_id();
    AuditActive {
        id: Set(audit_id),
        project_id: Set(project_id),
        baseline_id: Set(baseline_id),
        run_id: Set(run_id),
        batch: Set(batch),
        turn: Set(turn),
        dimensions: Set(dims_to_json(dims)),
        closed_count: Set(closed_count),
        summary: Set(if summary.is_empty() {
            None
        } else {
            Some(summary.to_string())
        }),
        status: Set(STATUS_ACTIVE.to_string()),
        created_at: Set(now),
    }
    .insert(tx)
    .await?;

    // gap 对账
    reconcile_gaps(tx, project_id, baseline_id, audit_id, dims, now).await?;
    Ok(audit_id)
}

/// 缺口对账（同事务调用）：
/// - 既有 open/asking gap，其维度在新审计中转 closed → closed（note="后续审计闭合"）
/// - 新缺口：同维度同描述的 open/asking gap 已存在 → 保持不动（不重置 asking）；
///   否则 insert open
async fn reconcile_gaps(
    tx: &impl ConnectionTrait,
    project_id: i64,
    baseline_id: Option<i64>,
    audit_id: i64,
    dims: &[DimensionAudit],
    now: i64,
) -> Result<(), AuditError> {
    // 既有未闭合缺口（scope = 项目 + 基线）
    let mut q = GapEntity::find()
        .filter(gap_item::Column::ProjectId.eq(project_id))
        .filter(gap_item::Column::Status.ne(STATUS_CLOSED))
        .to_owned();
    if let Some(bid) = baseline_id {
        q = q.filter(gap_item::Column::BaselineId.eq(bid));
    } else {
        q = q.filter(gap_item::Column::BaselineId.is_null());
    }
    let existing = q.all(tx).await?;

    // 维度 → 新审计是否 closed
    let closed_keys: std::collections::HashSet<&str> = dims
        .iter()
        .filter(|d| d.status == DimensionStatus::Closed)
        .map(|d| d.key)
        .collect();
    // 新缺口 (dimension, description) 集合
    let new_gaps: Vec<(&str, &GapDraft)> = dims
        .iter()
        .flat_map(|d| d.gaps.iter().map(move |g| (d.key, g)))
        .collect();

    // 既有缺口：维度转 closed → 闭合；否则若新审计仍报同缺口 → 保持不动
    for gap in &existing {
        if closed_keys.contains(gap.dimension.as_str()) {
            let active = GapActive {
                id: Set(gap.id),
                status: Set(STATUS_CLOSED.to_string()),
                close_note: Set(Some("后续审计闭合".to_string())),
                closed_at: Set(Some(now)),
                ..Default::default()
            };
            active.update(tx).await?;
        }
        // 维度未闭合：无论新审计是否仍报同缺口，既有行保持原状（不重置 asking）
    }

    // 新缺口：去重后 insert open（与既有 open/asking 同维度同描述视为同一缺口）
    let existing_keys: std::collections::HashSet<(String, String)> = existing
        .iter()
        .map(|g| (g.dimension.clone(), g.description.clone()))
        .collect();
    let mut inserted: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();
    for (dim, draft) in &new_gaps {
        let key = (dim.to_string(), draft.description.clone());
        if existing_keys.contains(&key) || !inserted.insert(key) {
            continue;
        }
        GapActive {
            id: Set(next_id()),
            project_id: Set(project_id),
            baseline_id: Set(baseline_id),
            audit_id: Set(audit_id),
            dimension: Set(dim.to_string()),
            description: Set(draft.description.clone()),
            suggestion: Set(draft.suggestion.clone()),
            status: Set(STATUS_OPEN.to_string()),
            close_note: Set(None),
            created_at: Set(now),
            closed_at: Set(None),
        }
        .insert(tx)
        .await?;
    }
    Ok(())
}

/// 窗口②（ADR-014）：用户驳回/补充依据 → 缺口带依据闭合；
/// "本期不做"经此通道确认后记入边界清单（close_note 即依据原文）
pub async fn close_gap(db: &DatabaseConnection, gap_id: i64, note: &str) -> Result<(), AuditError> {
    let active = GapActive {
        id: Set(gap_id),
        status: Set(STATUS_CLOSED.to_string()),
        close_note: Set(Some(note.to_string())),
        closed_at: Set(Some(now_millis())),
        ..Default::default()
    };
    active.update(db).await?;
    Ok(())
}

/// 收敛门禁状态（ADR-014 收敛门禁的数据源）
#[derive(Debug, Clone)]
pub enum GateStatus {
    /// 七维全 closed 且无 open/asking gap
    AllClosed { audit_id: i64 },
    /// 有审计但七维未全闭合或存在未闭合缺口（closed_count 供拒绝文案区分
    /// "有缺口"与"缺口清零但维度未全闭合"两种形态）
    OpenGaps {
        audit_id: i64,
        closed_count: i32,
        gaps: Vec<gap_item::Model>,
    },
    /// 该基线尚无 active 审计记录
    NoAudit,
}

impl GateStatus {
    /// gate 字符串（SSE payload 用）：all_closed / open_gaps / no_audit
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AllClosed { .. } => "all_closed",
            Self::OpenGaps { .. } => "open_gaps",
            Self::NoAudit => "no_audit",
        }
    }
}

/// 缺口清单人读渲染（009 门禁拒绝文本共用）：`[维度名] 描述 → 建议提问`，
/// 每行一条——发起侧（ask_user）与执行侧（seal_baseline）的缺口摘要同源，
/// 拒绝文本即行动清单，模型可直接转成 ask_user 问卷（ADR-014 设计要点）
pub fn render_gap_list(gaps: &[gap_item::Model]) -> String {
    gaps.iter()
        .map(|g| {
            let name = AUDIT_DIMENSIONS
                .iter()
                .find(|(k, _, _)| *k == g.dimension)
                .map(|(_, n, _)| *n)
                .unwrap_or(g.dimension.as_str());
            format!("[{}] {} → 建议提问：{}", name, g.description, g.suggestion)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 收敛门禁数据源：查 active 基线最新审计 + gap 状态。
/// 只认 active 记录（replaced 行不参与判定，避免旧审计残留放行/误导）。
/// 泛型 ConnectionTrait：seal_baseline 兜底校验在事务内调用（tx 即连接）。
pub async fn gate_status(
    db: &impl ConnectionTrait,
    project_id: i64,
    baseline_id: i64,
) -> Result<GateStatus, AuditError> {
    let Some(audit) = AuditEntity::find()
        .filter(completeness_audit::Column::ProjectId.eq(project_id))
        .filter(completeness_audit::Column::BaselineId.eq(baseline_id))
        .filter(completeness_audit::Column::Status.eq(STATUS_ACTIVE))
        .order_by_desc(completeness_audit::Column::CreatedAt)
        .order_by_desc(completeness_audit::Column::Id)
        .one(db)
        .await?
    else {
        return Ok(GateStatus::NoAudit);
    };

    let gaps = GapEntity::find()
        .filter(gap_item::Column::ProjectId.eq(project_id))
        .filter(gap_item::Column::BaselineId.eq(baseline_id))
        .filter(gap_item::Column::Status.ne(STATUS_CLOSED))
        .order_by_asc(gap_item::Column::CreatedAt)
        .all(db)
        .await?;

    if gaps.is_empty() && audit.closed_count == 7 {
        Ok(GateStatus::AllClosed { audit_id: audit.id })
    } else {
        Ok(GateStatus::OpenGaps {
            audit_id: audit.id,
            closed_count: audit.closed_count,
            gaps,
        })
    }
}

/// 收口审计跳过判定（ADR-015 修订）：本 run 内是否已产出过一份 gate 为
/// AllClosed 的 active 审计（baseline_seal 工具内联审计即此形态）。
/// 有则跳过 run 收口审计防重复；崩溃重试/job 重跑下以库为真源依然正确。
pub async fn run_audit_all_closed(
    db: &impl ConnectionTrait,
    project_id: i64,
    run_id: i64,
) -> Result<bool, AuditError> {
    let Some(audit) = AuditEntity::find()
        .filter(completeness_audit::Column::ProjectId.eq(project_id))
        .filter(completeness_audit::Column::RunId.eq(run_id))
        .filter(completeness_audit::Column::Status.eq(STATUS_ACTIVE))
        .order_by_desc(completeness_audit::Column::CreatedAt)
        .one(db)
        .await?
    else {
        return Ok(false);
    };
    let Some(baseline_id) = audit.baseline_id else {
        return Ok(false);
    };
    Ok(matches!(
        gate_status(db, project_id, baseline_id).await?,
        GateStatus::AllClosed { audit_id } if audit_id == audit.id
    ))
}

/// 执行者 digest（runner 注入用）：最近审计 + open 缺口清单的人读文本。
/// 取项目最新 active 审计（含维度判定概览）+ 该审计基线下未闭合缺口；
/// 无任何 active 审计 → None（不注入）。
pub async fn audit_digest(
    db: &DatabaseConnection,
    project_id: i64,
) -> Result<Option<String>, AuditError> {
    let Some(audit) = AuditEntity::find()
        .filter(completeness_audit::Column::ProjectId.eq(project_id))
        .filter(completeness_audit::Column::Status.eq(STATUS_ACTIVE))
        .order_by_desc(completeness_audit::Column::CreatedAt)
        .order_by_desc(completeness_audit::Column::Id)
        .one(db)
        .await?
    else {
        return Ok(None);
    };

    let dims: Vec<DimensionAudit> = parse_audit_json(&audit.dimensions)?;
    let lines: Vec<String> = dims
        .iter()
        .map(|d| {
            let name = AUDIT_DIMENSIONS
                .iter()
                .find(|(k, _, _)| *k == d.key)
                .map(|(_, n, _)| *n)
                .unwrap_or(d.key);
            format!("- {}：{}", name, d.status.as_str())
        })
        .collect();

    let mut q = GapEntity::find()
        .filter(gap_item::Column::ProjectId.eq(project_id))
        .filter(gap_item::Column::Status.ne(STATUS_CLOSED))
        .order_by_asc(gap_item::Column::CreatedAt)
        .to_owned();
    // 缺口 scope 跟随该审计的基线（None 时按项目全域取）
    if let Some(bid) = audit.baseline_id {
        q = q.filter(gap_item::Column::BaselineId.eq(bid));
    }
    let gaps = q.all(db).await?;

    let mut text = format!(
        "最近完整性审计（{}/7 维闭合，每轮收口自动更新）：\n{}",
        audit.closed_count,
        lines.join("\n")
    );
    if let Some(s) = &audit.summary {
        text.push_str(&format!("\n总评：{s}"));
    }
    if !gaps.is_empty() {
        let gap_lines: Vec<String> = gaps
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let name = AUDIT_DIMENSIONS
                    .iter()
                    .find(|(k, _, _)| *k == g.dimension)
                    .map(|(_, n, _)| *n)
                    .unwrap_or(g.dimension.as_str());
                format!(
                    "{}. [{}] {}（建议：{}）",
                    i + 1,
                    name,
                    g.description,
                    g.suggestion
                )
            })
            .collect();
        text.push_str(&format!("\n未闭合缺口：\n{}", gap_lines.join("\n")));
    }
    Ok(Some(text))
}
