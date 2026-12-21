//! 需求状态机：唯一流转入口（domain-extra-rule §4）
//!
//! gateway / agent 旁路写状态会被静态检测拦截，一切流转必须经本模块。
//!
//! 合法流转表（ADR-004 修订，三态四边语义中实际三条边）：
//! - drafted → confirmed     （用户确认；不动版本）
//! - confirmed → drafted     （用户回退 / Agent 修改重开；version + 1）
//! - confirmed → baselined   （seal 批量流转；不动版本——版本语义只随内容变更递增）
//!
//! baselined 无出边：终态禁写（domain-extra-rule §5），已归档条目的变更一律由
//! ADR-011 周期物化副本承载（开新基线时整集复制，副本置 confirmed）。
//!
//! 同状态重复流转视为幂等放行（返回原条目仅更新 status 字段值），
//! 使 confirm 接口对已确认条目天然幂等。

use crate::shared::models::requirement::{Model as RequirementModel, RequirementStatus};

/// 非法流转错误
#[derive(Debug, thiserror::Error)]
#[error("非法状态流转: {from:?} → {to:?}")]
pub struct StateError {
    pub from: RequirementStatus,
    pub to: RequirementStatus,
}

/// 需求状态流转（唯一入口）
pub fn transition(
    req: &RequirementModel,
    to: RequirementStatus,
) -> Result<RequirementModel, StateError> {
    let legal = matches!(
        (&req.status, &to),
        (RequirementStatus::Drafted, RequirementStatus::Confirmed)
            | (RequirementStatus::Confirmed, RequirementStatus::Drafted)
            | (RequirementStatus::Confirmed, RequirementStatus::Baselined)
    );

    if !legal && req.status != to {
        return Err(StateError {
            from: req.status.clone(),
            to,
        });
    }

    let mut next = req.clone();
    next.status = to;
    // confirmed → drafted：变更重开触发新版本；其余流转版本不变
    // （版本号语义 = "内容变更次数 + 1"，与 baseline_items.before_version 对账口径一致）
    if next.status == RequirementStatus::Drafted
        && req.status == RequirementStatus::Confirmed
    {
        next.version += 1;
    }
    Ok(next)
}
