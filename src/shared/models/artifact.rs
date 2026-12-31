//! artifacts 实体：产物登记（ADR-012，去版本化归属基线）
//!
//! 无 version 列——产物版本永远说基线的版本（baseline_version_no 联查填充）。
//! 唯一索引 (baseline_id, artifact_type) 保证同基线同类型只有一行，
//! 覆盖登记 = 更新该行（登记唯一入口见 shared::artifact_domain）。

use sea_orm::entity::prelude::*;

/// 产物类型（TEXT 列 snake_case）
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    EnumIter,
    DeriveActiveEnum,
    serde::Serialize,
    serde::Deserialize,
)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
#[serde(rename_all = "snake_case")]
pub enum ArtifactType {
    /// 需求规格说明书
    #[sea_orm(string_value = "srs")]
    Specification,
    /// PRD 文档
    #[sea_orm(string_value = "prd")]
    Prd,
    /// 用户故事文档
    #[sea_orm(string_value = "user_story")]
    UserStory,
    /// 用户用例集
    #[sea_orm(string_value = "use_case_set")]
    UseCaseSet,
    /// 验收标准文档（Gherkin）
    #[sea_orm(string_value = "acceptance")]
    Acceptance,
    /// 产品原型（sealed 基线派生产物，ADR-021；登记走 register_prototype 目录搬运）
    #[sea_orm(string_value = "prototype")]
    Prototype,
}

impl ArtifactType {
    /// 数据库存储字符串（同 string_value）
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Specification => "srs",
            Self::Prd => "prd",
            Self::UserStory => "user_story",
            Self::UseCaseSet => "use_case_set",
            Self::Acceptance => "acceptance",
            Self::Prototype => "prototype",
        }
    }

    /// 工具参数解析（非法值 None，registry 层引导模型纠偏）
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "srs" => Some(Self::Specification),
            "prd" => Some(Self::Prd),
            "user_story" => Some(Self::UserStory),
            "use_case_set" => Some(Self::UseCaseSet),
            "acceptance" => Some(Self::Acceptance),
            "prototype" => Some(Self::Prototype),
            _ => None,
        }
    }

    /// 中文展示名（前端类型徽标 / SSE typeLabel）
    pub fn as_label(&self) -> &'static str {
        match self {
            Self::Specification => "需求规格说明书",
            Self::Prd => "PRD 文档",
            Self::UserStory => "用户故事文档",
            Self::UseCaseSet => "用户用例集",
            Self::Acceptance => "验收标准文档",
            Self::Prototype => "产品原型",
        }
    }

    /// 归类目录名（artifacts/{dir_name}/ 单点维护，避免各处硬编码）
    pub fn as_dir_name(&self) -> &'static str {
        match self {
            Self::Specification => "需求规格说明书",
            Self::Prd => "PRD文档",
            Self::UserStory => "用户故事",
            Self::UseCaseSet => "用户用例集",
            Self::Acceptance => "验收标准",
            // ASCII：该目录名出现在预览 URL 的 {*path} 段里，中文逼 URL 编码无收益（ADR-021）
            Self::Prototype => "prototype",
        }
    }
}

/// 产物登记表
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "artifacts")]
pub struct Model {
    /// 雪花 ID
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    /// 归属基线（登记时 = 活跃 open 基线）
    pub baseline_id: i64,
    pub artifact_type: ArtifactType,
    /// workspace 内相对路径（artifacts/{type_dir}/{日期}-baseline{n}.{ext}），机器真源
    pub relative_path: String,
    /// 人读展示名（预览卡片标题）
    pub file_name: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
