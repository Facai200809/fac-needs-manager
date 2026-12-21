//! 音频转写 stub：外部 API 接入属后续阶段，接口先冻结

use super::{DocumentParser, ParsedDoc};
use crate::shared::workspace_fs::WorkspaceFs;

/// 音频转写解析器（v1 stub，仅冻结接口）
pub struct TranscribeParser;

#[async_trait::async_trait]
impl DocumentParser for TranscribeParser {
    fn supports(&self, suffix: &str) -> bool {
        matches!(suffix, "mp3" | "wav" | "m4a")
    }

    async fn parse(&self, _ws: &WorkspaceFs, rel_path: &str) -> anyhow::Result<ParsedDoc> {
        anyhow::bail!("音频转写将在后续阶段接入（{rel_path}）")
    }
}
