//! summarizer_flow：纪要总结执行体（ADR-017）
//! （FDE_TEST_DATABASE_URL 活体库，必须指向独立 fnm_test 库，严禁开发库——
//! test_resolver 需种入 mock provider/model 行）
//!
//! 覆盖目标: src::agent::summarizer::summarize_fragment

use std::sync::Arc;

use crate::agent::provider::StreamEvent;
use crate::agent::summarizer::{MINUTES_SECTION_MAX_CHARS, SummarizeInput, summarize_fragment};
use crate::test::common::{MockProvider, connect_test_db, step_text, test_resolver};

fn input<'a>(seq: i32, text: &'a str, tail: Option<&'a str>) -> SummarizeInput<'a> {
    SummarizeInput {
        prev_minutes_tail: tail,
        fragment_seq: seq,
        fragment_text: text,
    }
}

/// 正常输出：返回纪要小节文本（非空、已 trim）
#[tokio::test]
async fn summarize_returns_section_text() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let mock = Arc::new(MockProvider::new(vec![step_text(
        "### 片段 1\n- 会议要点：客户要求报表导出\n- 关键决策/结论：无\n- 待澄清问题：无",
    )]));
    let llm = test_resolver(&db, mock.clone()).await;
    let out = summarize_fragment(&llm, None, input(1, "客户说要报表导出", None))
        .await
        .expect("调用环境正常");
    let text = out.expect("首次即成功");
    assert!(text.starts_with("### 片段 1"));
    assert!(text.contains("报表导出"));
}

/// 既有纪要尾部传入（上下文延续输入）；输出超上限被截断
#[tokio::test]
async fn overlong_output_truncated_to_limit() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let long = "纪".repeat(MINUTES_SECTION_MAX_CHARS + 500);
    let mock = Arc::new(MockProvider::new(vec![step_text(&long)]));
    let llm = test_resolver(&db, mock.clone()).await;
    let out = summarize_fragment(&llm, None, input(2, "片段原文", Some("既有纪要尾部")))
        .await
        .expect("调用环境正常")
        .expect("成功返回");
    assert_eq!(out.chars().count(), MINUTES_SECTION_MAX_CHARS, "超限截断");
}

/// 校验失败重试耗尽 → Ok(None)（调用方回退原文，隐形失败）
#[tokio::test]
async fn empty_output_exhausts_retry_returns_none() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    // 两次调用都返回空白 → 校验失败重试耗尽 → None
    let mock = Arc::new(MockProvider::new(vec![
        step_text("   "),
        step_text("  \n "),
    ]));
    let llm = test_resolver(&db, mock.clone()).await;
    let out = summarize_fragment(&llm, None, input(1, "片段原文", None))
        .await
        .expect("重试耗尽是 Ok(None) 而非 Err");
    assert!(out.is_none(), "校验两次失败 → 隐形回退 None");
    assert_eq!(mock.calls(), 2, "重试 2 次后耗尽");
}

/// summarizer-model 解析失败 → Ok(None) 回退（纪要层故障不 fail 流程）
#[tokio::test]
async fn unresolved_model_falls_back_to_none() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let mock = Arc::new(MockProvider::new(vec![step_text("### 片段 1")]));
    let llm = test_resolver(&db, mock.clone()).await;
    // 未登记的模型名 → resolve 失败 → None
    let out = summarize_fragment(&llm, Some("no-such-model"), input(1, "片段原文", None))
        .await
        .expect("解析失败是 Ok(None) 而非 Err");
    assert!(out.is_none());
    assert_eq!(mock.calls(), 0, "解析失败不发起 LLM 调用");
}

/// 流失败计入重试：第一次 Failed、第二次成功 → 成功返回
#[tokio::test]
async fn stream_failure_retries_then_succeeds() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let mock = Arc::new(MockProvider::new(vec![
        vec![StreamEvent::Failed("boom".to_string())],
        step_text("### 片段 1\n- 会议要点：OK"),
    ]));
    let llm = test_resolver(&db, mock.clone()).await;
    let out = summarize_fragment(&llm, None, input(1, "片段原文", None))
        .await
        .expect("调用环境正常")
        .expect("重试后成功");
    assert!(out.contains("OK"));
    assert_eq!(mock.calls(), 2);
}
