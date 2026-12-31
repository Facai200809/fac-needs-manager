//! state_transition：三态合法路径 / 非法跳转 / 版本递增（ADR-004 修订）

use crate::shared::models::requirement::{Model, RequirementStatus};
use crate::shared::state::transition;
use serde_json::json;

fn req_with(status: RequirementStatus) -> Model {
    Model {
        id: 1,
        project_id: 1,
        title: "测试需求".to_string(),
        story: "作为...想要...以便...".to_string(),
        acceptance_criteria: json!([]),
        status,
        version: 1,
        baseline_id: 1,
        origin_id: 1,
        deleted_at: None,
        created_at: 0,
        updated_at: 0,
    }
}

/// 正向全链：drafted → confirmed → baselined（baselined 为终态）
#[test]
fn legal_path_full_flow() {
    let r = transition(
        &req_with(RequirementStatus::Drafted),
        RequirementStatus::Confirmed,
    )
    .expect("drafted→confirmed 应合法");
    let r = transition(&r, RequirementStatus::Baselined).expect("confirmed→baselined 应合法");
    assert_eq!(r.status, RequirementStatus::Baselined);
    assert_eq!(r.version, 1, "常规流转不变更版本");
}

/// 版本递增收敛到一条边：confirmed → drafted version+1；
/// drafted→confirmed 与 confirmed→baselined 均不动版本
#[test]
fn only_confirmed_to_drafted_bumps_version() {
    let drafted = req_with(RequirementStatus::Drafted);
    let confirmed = transition(&drafted, RequirementStatus::Confirmed).expect("");
    assert_eq!(confirmed.version, 1, "drafted→confirmed 不跳版本");

    let reopened = transition(&confirmed, RequirementStatus::Drafted)
        .expect("confirmed→drafted 应合法（变更重开）");
    assert_eq!(reopened.version, 2, "变更重开版本 +1");

    let reconfirmed = transition(&reopened, RequirementStatus::Confirmed).expect("");
    assert_eq!(reconfirmed.version, 2, "回确认不跳版本");
    let baselined = transition(&reconfirmed, RequirementStatus::Baselined).expect("");
    assert_eq!(baselined.version, 2, "confirmed→baselined 不跳版本");
}

/// baselined 无出边（终态禁写第二道防线）：任何 to 均拒绝
#[test]
fn baselined_is_terminal_no_outgoing_edges() {
    let baselined = req_with(RequirementStatus::Baselined);
    assert!(
        transition(&baselined, RequirementStatus::Drafted).is_err(),
        "baselined→drafted 应拒绝（变更由周期物化副本承载）"
    );
    assert!(
        transition(&baselined, RequirementStatus::Confirmed).is_err(),
        "baselined→confirmed 应拒绝"
    );
}

/// 非法跳转：drafted 直跳 baselined 必须经 confirmed
#[test]
fn illegal_jumps_rejected() {
    assert!(
        transition(
            &req_with(RequirementStatus::Drafted),
            RequirementStatus::Baselined
        )
        .is_err()
    );
}

/// 同状态重复流转幂等放行（confirm 接口天然幂等的前提）
#[test]
fn idempotent_same_state_allowed() {
    for status in [
        RequirementStatus::Drafted,
        RequirementStatus::Confirmed,
        RequirementStatus::Baselined,
    ] {
        let r = transition(&req_with(status.clone()), status.clone());
        assert!(r.is_ok(), "{status:?} 同状态幂等放行");
    }
}
