//! questionnaire_rounds 实体：问卷轮次（一次 ask_user 挂起 = 一轮，可含多个挂起调用/多题）
//!
//! run.state.suspendedCalls 仍是 checkpoint 契约真源；本表是其"面向人"的展开副本 + 溯源真源（ADR-009）。

use sea_orm::entity::prelude::*;

/// 轮次状态（TEXT 列 snake_case）
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum RoundStatus {
    /// 收集中
    #[sea_orm(string_value = "collecting")]
    Collecting,
    /// 已提交（答案已写入 + Resume 已入队）
    #[sea_orm(string_value = "submitted")]
    Submitted,
    /// 同 run 被新一轮问卷取代
    #[sea_orm(string_value = "superseded")]
    Superseded,
    /// run 收口（completed/failed/budget_exhausted）时仍未提交
    #[sea_orm(string_value = "invalidated")]
    Invalidated,
}

impl RoundStatus {
    /// 数据库存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Collecting => "collecting",
            Self::Submitted => "submitted",
            Self::Superseded => "superseded",
            Self::Invalidated => "invalidated",
        }
    }
}

/// 轮次用途（TEXT 列 snake_case）：定稿确认卷是 ask_user 的语义标签（ADR-011），
/// submit 侧按轮次 purpose 识别定稿卷并触发 seal，不解析答卷文本
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum RoundPurpose {
    /// 常规提问（缺省）
    #[sea_orm(string_value = "ask")]
    Ask,
    /// 基线定稿确认卷（用户提交 → seal）
    #[sea_orm(string_value = "baseline_seal")]
    BaselineSeal,
}

impl RoundPurpose {
    /// 数据库存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::BaselineSeal => "baseline_seal",
        }
    }
}

/// 问卷轮次表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "questionnaire_rounds")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    /// 冗余项目 ID：按项目直查溯源免 join
    pub project_id: i64,
    /// 产生该轮的 run
    pub run_id: i64,
    /// 挂起坐标（对齐 run.batch）
    pub batch: i32,
    pub turn: Option<i32>,
    /// Agent 挂起 summary（如"等待你的回答 0/7"）
    pub summary: Option<String>,
    pub status: RoundStatus,
    /// 本轮挂起调用 toolUseId 数组（Resume decisions 生成依据）
    pub tool_use_ids: Json,
    /// 轮次用途（ask / baseline_seal，缺省 ask）
    pub purpose: RoundPurpose,
    /// 定稿确认卷对应的基线（仅 purpose=baseline_seal 填写，出卷时落活跃基线）
    pub baseline_id: Option<i64>,
    pub created_at: i64,
    pub submitted_at: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
