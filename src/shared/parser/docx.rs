//! docx 解析：zip 读 word/document.xml，手工提取 `<w:t>` 文本
//!
//! 偏差说明（相对计划）：docx-rs 只支持写不支持读，故用 zip + 文本提取实现。

use serde_json::json;
use std::io::Read;

use super::{DocumentParser, ParsedDoc};
use crate::shared::workspace_fs::WorkspaceFs;

/// docx 解析器
pub struct DocxParser;

#[async_trait::async_trait]
impl DocumentParser for DocxParser {
    fn supports(&self, suffix: &str) -> bool {
        suffix == "docx"
    }

    async fn parse(&self, ws: &WorkspaceFs, rel_path: &str) -> anyhow::Result<ParsedDoc> {
        let bytes = ws.read(rel_path).await?;
        let rel = rel_path.to_string();
        let text = tokio::task::spawn_blocking(move || parse_docx_bytes(&bytes, &rel))
            .await
            .map_err(|e| anyhow::anyhow!("docx 解析任务失败: {e}"))??;
        Ok(ParsedDoc {
            meta: json!({"format": "docx", "path": rel_path}),
            text,
        })
    }
}

/// 解析 docx 字节流（同步）：读 zip 内 word/document.xml，提取全部 `<w:t>` 文本
fn parse_docx_bytes(bytes: &[u8], rel: &str) -> anyhow::Result<String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|e| anyhow::anyhow!("打开 {rel} 失败: {e}"))?;
    let mut xml = String::new();
    {
        let mut entry = archive
            .by_name("word/document.xml")
            .map_err(|e| anyhow::anyhow!("{rel} 缺少 word/document.xml: {e}"))?;
        entry.read_to_string(&mut xml)?;
    }

    // 逐段提取 <w:t ...>text</w:t>（手工解析，避免引入额外 xml 依赖）
    let mut out = String::new();
    let mut rest = xml.as_str();
    while let Some(start) = rest.find("<w:t") {
        let after_tag = &rest[start..];
        let Some(gt) = after_tag.find('>') else { break };
        let body = &after_tag[gt + 1..];
        let Some(end) = body.find("</w:t>") else {
            break;
        };
        out.push_str(&body[..end]);
        rest = &body[end..];
    }
    if out.is_empty() {
        anyhow::bail!("{rel} 未提取到文本内容");
    }
    Ok(out)
}
