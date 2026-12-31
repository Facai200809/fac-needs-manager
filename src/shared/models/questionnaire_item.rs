//! questionnaire_items 实体：单道题（轮内扁平化顺序展开自各挂起调用）

use sea_orm::entity::prelude::*;

/// 题目状态（TEXT 列 snake_case）
#[derive(
    Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, serde::Serialize, serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    #[sea_orm(string_value = "unanswered")]
    Unanswered,
    #[sea_orm(string_value = "answered")]
    Answered,
    /// 用户显式跳过（ADR-009 Q4：跳过视为完成，tool_result 注入"（用户跳过）"）
    #[sea_orm(string_value = "skipped")]
    Skipped,
}

impl ItemStatus {
    /// 数据库存储字符串
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Unanswered => "unanswered",
            Self::Answered => "answered",
            Self::Skipped => "skipped",
        }
    }
}

/// 问卷题目表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "questionnaire_items")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub round_id: i64,
    /// 冗余项目 ID：按项目直查溯源免 join
    pub project_id: i64,
    /// Agent 的 question_id，缺省回退下标字符串（现规则）
    pub question_key: String,
    /// 轮内顺序（跨调用按 suspendedCalls 顺序扁平化）
    pub sort_order: i32,
    /// 问题文本（args.questions[].text）
    pub question: String,
    /// 快捷选项字符串数组
    pub options: Option<Json>,
    /// ask_user args 的 multi_select（默认 false；不落库则历史回显丢失多选语义）
    pub multi_select: bool,
    /// 用户答案（skip 时为空）
    pub answer: Option<String>,
    /// 答卷附言（原 content 文本通道语义保留，不与结构化 answer 混列）
    pub answer_text: Option<String>,
    /// 人话版题面（翻译者产物；NULL=未翻译/回退，读取侧 fallback question）
    pub display_question: Option<String>,
    /// 人话版选项（前缀下标与前 N 项原版 options 一一对应，末尾可多一项
    /// 「你帮我定」逃生选项；提交侧按下标直映射回原版选项的结构前提）
    pub display_options: Option<Json>,
    /// 用户实际提交的答案文本（回显用：用户回看必须认得自己答过的内容）
    pub display_answer: Option<String>,
    /// 答案来源（ADR-017 决策 3）：user=用户提交 / meeting=模型从会议内容提取代答；
    /// NULL = 旧数据（迁移前无来源语义）
    pub answer_source: Option<String>,
    pub status: ItemStatus,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
