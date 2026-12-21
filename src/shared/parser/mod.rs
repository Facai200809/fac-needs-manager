//! 解析器白名单（ADR-006）：全 crate 唯一文件解析入口
//!
//! 按后缀挑选解析器；无匹配解析器即明确报错，不提供脚本 fallback，
//! 守住"无任意代码执行"边界。OCR / 音频转写 v1 留 stub。

pub mod csv;
pub mod docx;
pub mod ocr;
pub mod pdf;
pub mod transcribe;
pub mod xlsx;

use serde_json::Value;

use crate::shared::workspace_fs::WorkspaceFs;

/// 解析产物
#[derive(Clone, Debug)]
pub struct ParsedDoc {
    /// 提取出的纯文本
    pub text: String,
    /// 解析器附加元信息
    pub meta: Value,
}

/// 文档解析器 trait（接口先冻结，外部 API 接入不改变调用方）
#[async_trait::async_trait]
pub trait DocumentParser: Send + Sync {
    /// 是否支持该后缀（不含点，小写）
    fn supports(&self, suffix: &str) -> bool;
    /// 解析项目空间内相对路径指向的文件
    async fn parse(&self, ws: &WorkspaceFs, rel_path: &str) -> anyhow::Result<ParsedDoc>;
}

/// 提取后缀（小写、不含点）；无后缀返回 None
pub fn suffix_of(rel_path: &str) -> Option<String> {
    std::path::Path::new(rel_path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
}

/// 按后缀挑选解析器并解析；无匹配解析器 → 明确报错（不 fallback 执行任何脚本）
pub async fn parse_file(ws: &WorkspaceFs, rel_path: &str) -> anyhow::Result<ParsedDoc> {
    let suffix = suffix_of(rel_path)
        .ok_or_else(|| anyhow::anyhow!("无法识别文件后缀: {rel_path}"))?;

    let parsers: Vec<std::sync::Arc<dyn DocumentParser>> = vec![
        std::sync::Arc::new(xlsx::XlsxParser),
        std::sync::Arc::new(csv::CsvParser),
        std::sync::Arc::new(docx::DocxParser),
        std::sync::Arc::new(pdf::PdfParser),
        std::sync::Arc::new(ocr::OcrParser),
        std::sync::Arc::new(transcribe::TranscribeParser),
    ];

    let parser = parsers
        .iter()
        .find(|p| p.supports(&suffix))
        .ok_or_else(|| anyhow::anyhow!("不支持的文件类型 .{suffix}: {rel_path}（白名单外）"))?;

    parser.parse(ws, rel_path).await
}
