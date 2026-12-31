//! xlsx 解析（calamine）

use serde_json::json;

use super::{DocumentParser, ParsedDoc};
use crate::shared::workspace_fs::WorkspaceFs;

/// xlsx 解析器：逐 sheet 展开为制表符分隔文本
pub struct XlsxParser;

#[async_trait::async_trait]
impl DocumentParser for XlsxParser {
    fn supports(&self, suffix: &str) -> bool {
        suffix == "xlsx" || suffix == "xls"
    }

    async fn parse(&self, ws: &WorkspaceFs, rel_path: &str) -> anyhow::Result<ParsedDoc> {
        let bytes = ws.read(rel_path).await?;
        // calamine 同步解析，放阻塞线程避免卡 runtime
        let rel = rel_path.to_string();
        let text = tokio::task::spawn_blocking(move || parse_xlsx_bytes(&bytes, &rel))
            .await
            .map_err(|e| anyhow::anyhow!("xlsx 解析任务失败: {e}"))??;
        Ok(ParsedDoc {
            meta: json!({"format": "xlsx", "path": rel_path}),
            text,
        })
    }
}

/// 解析 xlsx 字节流为文本（同步）
fn parse_xlsx_bytes(bytes: &[u8], rel: &str) -> anyhow::Result<String> {
    use calamine::Reader;
    let cursor = std::io::Cursor::new(bytes);
    let mut workbook = calamine::open_workbook_auto_from_rs(cursor)
        .map_err(|e| anyhow::anyhow!("打开 {rel} 失败: {e}"))?;
    let mut out = String::new();
    let sheet_names = workbook.sheet_names().to_vec();
    for name in sheet_names {
        let range = workbook
            .worksheet_range(&name)
            .map_err(|e| anyhow::anyhow!("读取 sheet {name} 失败: {e}"))?;
        out.push_str(&format!("## Sheet: {name}\n"));
        for row in range.rows() {
            let cells: Vec<String> = row
                .iter()
                .map(|c| match c {
                    calamine::Data::Empty => String::new(),
                    other => other.to_string(),
                })
                .collect();
            out.push_str(&cells.join("\t"));
            out.push('\n');
        }
        out.push('\n');
    }
    Ok(out)
}
