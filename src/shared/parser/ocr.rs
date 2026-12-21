//! OCR 解析 stub：外部 API 接入属后续阶段，接口先冻结

use super::{DocumentParser, ParsedDoc};
use crate::shared::workspace_fs::WorkspaceFs;

/// OCR 解析器（v1 stub，仅冻结接口）
pub struct OcrParser;

#[async_trait::async_trait]
impl DocumentParser for OcrParser {
    fn supports(&self, suffix: &str) -> bool {
        matches!(suffix, "png" | "jpg" | "jpeg")
    }

    async fn parse(&self, _ws: &WorkspaceFs, rel_path: &str) -> anyhow::Result<ParsedDoc> {
        anyhow::bail!("OCR 解析将在后续阶段接入（{rel_path}）")
    }
}
