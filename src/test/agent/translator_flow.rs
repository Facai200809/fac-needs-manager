//! translator_flow：翻译者人话化调用 / 结构校验 / 重试回退（ADR-016）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::agent::translator

use std::sync::Arc;

use serde_json::json;

use crate::agent::provider::StreamEvent;
use crate::agent::translator::{SourceQuestion, translate_questions};
use crate::shared::models::base::next_id;
use crate::test::common::{MockProvider, connect_test_db, step_text};

/// 标准输入：一题带选项 + 一题无选项
fn source_questions() -> Vec<SourceQuestion> {
    vec![
        SourceQuestion {
            key: "q1".to_string(),
            text: "部署环境是私有化部署还是 SaaS？".to_string(),
            options: Some(vec!["私有化部署".to_string(), "SaaS".to_string()]),
        },
        SourceQuestion {
            key: "q2".to_string(),
            text: "预算上限？".to_string(),
            options: None,
        },
    ]
}

/// 翻译输出 JSON 文本（markdown fence 包裹，容忍性一并覆盖）
fn translate_text(entries: &[(&str, &str, Option<Vec<&str>>)]) -> String {
    let arr: Vec<serde_json::Value> = entries
        .iter()
        .map(|(k, t, opts)| {
            let options = opts
                .as_ref()
                .map(|o| o.iter().map(|s| json!(s)).collect::<Vec<_>>());
            json!({ "key": k, "display_text": t, "display_options": options })
        })
        .collect();
    format!("```json\n{}\n```", json!({ "translations": arr }))
}

/// 翻译成功：输出与输入按下标一一对应，key 原样回传
#[tokio::test]
async fn translate_success_maps_one_to_one() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let mock = MockProvider::new(vec![step_text(&translate_text(&[
        (
            "q1",
            "软件装在你们公司自己的服务器上，还是直接用我们云上的版本？",
            Some(vec![
                "装在自己服务器上（私有化部署）",
                "直接用云上版本（SaaS）",
            ]),
        ),
        ("q2", "这块您打算大概花多少钱以内搞定？", None),
    ]))]);
    let llm = crate::test::common::test_resolver(&db, Arc::new(mock)).await;

    let out = translate_questions(&llm, None, "客户在聊库存系统部署方式", &source_questions())
        .await
        .expect("不报错")
        .expect("应成功");
    assert_eq!(out.len(), 2, "题数一致");
    assert_eq!(out[0].key, "q1");
    assert_eq!(out[1].key, "q2", "key 原样回传");
    assert_eq!(
        out[0]
            .display_options
            .as_ref()
            .expect("有选项题出选项")
            .len(),
        2,
        "选项数与原版一致"
    );
    assert!(out[1].display_options.is_none(), "无选项题仅翻译题面");
}

/// 校验失败（题数不符）→ 带错误重试 2 次后 Ok(None)，不 Err
#[tokio::test]
async fn translate_validation_fail_retries_then_none() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    // 输入 2 题只回 1 题（两次都错）
    let bad = translate_text(&[("q1", "凑数题面", None)]);
    let mock = MockProvider::new(vec![step_text(&bad), step_text(&bad)]);
    let llm = crate::test::common::test_resolver(&db, Arc::new(mock)).await;

    let out = translate_questions(&llm, None, "摘要", &source_questions())
        .await
        .expect("回退语义是 Ok(None) 而非 Err");
    assert!(out.is_none(), "两次校验失败应整体回退");
}

/// 有选项题末尾追加「你帮我定」逃生选项（原版长度+1）通过校验
#[tokio::test]
async fn translate_escape_option_allowed() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let src = vec![SourceQuestion {
        key: "q1".to_string(),
        text: "需要对接 ERP 吗？".to_string(),
        options: Some(vec!["需要".to_string(), "不需要".to_string()]),
    }];
    let mock = MockProvider::new(vec![step_text(&translate_text(&[(
        "q1",
        "你们需要把系统跟公司现有的 ERP 打通吗（就是让两边数据自动同步）？",
        Some(vec!["要打通", "不用", "你帮我定"]),
    )]))]);
    let llm = crate::test::common::test_resolver(&db, Arc::new(mock)).await;

    let out = translate_questions(&llm, None, "摘要", &src)
        .await
        .expect("不报错")
        .expect("逃生选项合法");
    assert_eq!(
        out[0].display_options.as_ref().expect("有选项").len(),
        3,
        "原版 2 项 + 1 项逃生选项"
    );
}

/// 无选项题附选项 → 校验拒绝（两次重试耗尽回退）
#[tokio::test]
async fn translate_no_option_question_rejects_escape() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let src = vec![SourceQuestion {
        key: "q1".to_string(),
        text: "预算上限？".to_string(),
        options: None,
    }];
    // 无选项题却输出了 display_options（两次都错）
    let bad = translate_text(&[("q1", "预算多少？", Some(vec!["十万内", "你帮我定"]))]);
    let mock = MockProvider::new(vec![step_text(&bad), step_text(&bad)]);
    let llm = crate::test::common::test_resolver(&db, Arc::new(mock)).await;

    let out = translate_questions(&llm, None, "摘要", &src)
        .await
        .expect("回退语义是 Ok(None) 而非 Err");
    assert!(out.is_none(), "无选项题附选项应整体回退");
}

/// LLM 流失败 → Ok(None) 不 Err（翻译失败隐形回退，不 fail run）
#[tokio::test]
async fn translate_llm_failure_falls_back_none() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let mock = MockProvider::new(vec![vec![StreamEvent::Failed("模拟断流".to_string())]]);
    let llm = crate::test::common::test_resolver(&db, Arc::new(mock)).await;

    let out = translate_questions(&llm, None, "摘要", &source_questions())
        .await
        .expect("回退语义是 Ok(None) 而非 Err");
    assert!(out.is_none(), "流失败应回退 None");
}

/// 空题面集：直接 Some(空)（不发起 LLM 调用）
#[tokio::test]
async fn translate_empty_input_short_circuits() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let mock = MockProvider::new(vec![]);
    let llm = crate::test::common::test_resolver(&db, Arc::new(mock)).await;

    let out = translate_questions(&llm, None, "摘要", &[])
        .await
        .expect("不报错")
        .expect("空输入直接成功");
    assert!(out.is_empty());
    // next_id 引用防死码（测试库项目隔离习惯来源）
    let _ = next_id();
}
