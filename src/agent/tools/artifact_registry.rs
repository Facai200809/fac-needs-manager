//! artifact_registry：产物登记工具（ADR-012 两参工具）
//!
//! 模型产出文档后调用：传 workspace 内相对路径 + 产物类型，服务端推导归属
//! （活跃 open 基线）与版本语义。领域错误转 error 结果回模型引导纠偏；
//! 成功结果带 finalPath——模型后续轮次引用最终路径，避免引用已被搬运删除的源路径。

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::shared::artifact_domain::{self, ArtifactError, RegisterInput};
use crate::shared::models::artifact::ArtifactType;
use crate::shared::workspace_fs::WorkspaceFs;

use super::{Tool, ToolContext, ToolResult, ToolSpec};

/// artifact_registry 工具
pub struct ArtifactRegistry;

#[async_trait]
impl Tool for ArtifactRegistry {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "artifact_registry".to_string(),
            description: "登记产物文档到当前进行中的基线（归属与版本由服务端推导）。\
                在生成文档文件落盘到工作空间后调用；同类型重复登记会覆盖旧版。\
                基线定稿（sealed）后产物冻结，不可登记。\
                五类产物（srs/prd/user_story/use_case_set/acceptance）全部登记齐全是基线定稿的前置条件，\
                定稿确认前请自查是否缺类。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "文档在 workspace 内的相对路径（生成产物后调用，如 docs/srs.md）"},
                    "artifact_type": {
                        "type": "string",
                        "enum": ["srs", "prd", "user_story", "use_case_set", "acceptance"],
                        "description": "产物类型：srs=需求规格说明书 / prd=PRD / user_story=用户故事 / use_case_set=用例集 / acceptance=验收标准"
                    }
                },
                "required": ["path", "artifact_type"]
            }),
        }
    }

    async fn call(&self, args: Value, ctx: &ToolContext) -> ToolResult {
        let Some(path) = args.get("path").and_then(|v| v.as_str()) else {
            return ToolResult::error("缺少必填参数 path（文档在 workspace 内的相对路径）");
        };
        let Some(type_str) = args.get("artifact_type").and_then(|v| v.as_str()) else {
            return ToolResult::error(
                "缺少必填参数 artifact_type（srs/prd/user_story/use_case_set/acceptance）",
            );
        };
        let Some(t) = ArtifactType::parse(type_str) else {
            return ToolResult::error(format!(
                "未知产物类型 {type_str}，可选：srs / prd / user_story / use_case_set / acceptance"
            ));
        };
        let db = match ctx.db() {
            Ok(db) => db,
            Err(e) => return ToolResult::error(e),
        };
        // 文件操作经 WorkspaceFs 派生根（红线 §2），工具内不自拼路径
        let ws = WorkspaceFs::from_project_root(ctx.workspace.clone());
        match artifact_domain::register_artifact(
            db,
            &ws,
            ctx.project_id,
            RegisterInput {
                source_rel_path: path.to_string(),
                artifact_type: t,
            },
        )
        .await
        {
            Ok((m, version_no)) => ToolResult::ok(format!(
                "{}\n产物已归档至 open 基线 {}；基线定稿（sealed）后产物冻结，不可再改。",
                super::baseline_create::json_string(&json!({
                    "artifactId": m.id,
                    "baselineId": m.baseline_id,
                    "versionNo": version_no,
                    "finalPath": m.relative_path,
                    "typeLabel": m.artifact_type.as_label(),
                })),
                m.baseline_id,
            )),
            Err(ArtifactError::NoOpenBaseline) => ToolResult::error(
                "无 open 基线，产物无处归属：产物需在变更周期内登记，\
                 请先与用户确认变更意图后用 baseline_create 开启周期",
            ),
            Err(ArtifactError::BaselineSealed) => ToolResult::error(
                "基线已定稿，产物冻结，不可登记或覆盖；如需变更请与用户确认后开启新周期",
            ),
            Err(ArtifactError::SourceMissing(p)) => ToolResult::error(format!(
                "源文件不存在：{p}。先落盘文档再登记（workspace_files 可查已写入文件）"
            )),
            Err(ArtifactError::InvalidPath(p)) => {
                ToolResult::error(format!("路径越界或非法：{p}。请使用 workspace 内相对路径"))
            }
            Err(e) => ToolResult::error(format!("登记产物失败: {e}")),
        }
    }
}
