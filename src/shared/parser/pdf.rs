//! pdf 文本抽取（pdf-extract）

use serde_json::json;

use super::{DocumentParser, ParsedDoc};
use crate::shared::workspace_fs::WorkspaceFs;

/// pdf 解析器
pub struct PdfParser;

#[async_trait::async_trait]
impl DocumentParser for PdfParser {
    fn supports(&self, suffix: &str) -> bool {
        suffix == "pdf"
    }

    async fn parse(&self, ws: &WorkspaceFs, rel_path: &str) -> anyhow::Result<ParsedDoc> {
        let bytes = ws.read(rel_path).await?;
        let rel = rel_path.to_string();
        let text = tokio::task::spawn_blocking(move || {
            pdf_extract::extract_text_from_mem(&bytes)
                .map_err(|e| anyhow::anyhow!("解析 {rel} 失败: {e}"))
        })
        .await
        .map_err(|e| anyhow::anyhow!("pdf 解析任务失败: {e}"))??;
        Ok(ParsedDoc {
            meta: json!({"format": "pdf", "path": rel_path}),
            text,
        })
    }
}
