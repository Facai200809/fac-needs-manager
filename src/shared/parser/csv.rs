//! csv 解析（csv crate）

use serde_json::json;

use super::{DocumentParser, ParsedDoc};
use crate::shared::workspace_fs::WorkspaceFs;

/// csv 解析器：逐行拼接为制表符分隔文本（首行视为表头）
pub struct CsvParser;

#[async_trait::async_trait]
impl DocumentParser for CsvParser {
    fn supports(&self, suffix: &str) -> bool {
        suffix == "csv"
    }

    async fn parse(&self, ws: &WorkspaceFs, rel_path: &str) -> anyhow::Result<ParsedDoc> {
        let bytes = ws.read(rel_path).await?;
        let text = String::from_utf8_lossy(&bytes);

        let mut out = String::new();
        let mut records = csv::ReaderBuilder::new()
            .has_headers(false)
            .from_reader(text.as_bytes());
        for record in records.records() {
            let record = record.map_err(|e| anyhow::anyhow!("解析 {rel_path} 失败: {e}"))?;
            let fields: Vec<String> = record.iter().map(|s| s.to_string()).collect();
            out.push_str(&fields.join("\t"));
            out.push('\n');
        }

        Ok(ParsedDoc {
            meta: json!({"format": "csv", "path": rel_path}),
            text: out,
        })
    }
}
