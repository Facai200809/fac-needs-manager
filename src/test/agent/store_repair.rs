//! store 恢复防御测试：repair_tool_pairing 修复历史损伤的 tool 配对序列。
//!
//! 背景：旧版挂起路径丢弃同轮已完成工具结果，chat_messages 里留下
//! assistant(tool_calls) 只有部分 tool 响应的损伤轮；checkpoint 全量重放时
//! DeepSeek 全量校验配对 → 后续所有 Resume 请求 400（用户实测症状：
//! "提交问卷必 400、聊天'继续'正常"，因为新 run 用干净历史）。

use crate::agent::store::repair_tool_pairing;
use crate::shared::schema::chat::{ContentBlock, Message, MessageRole};

use serde_json::json;

fn assistant_tool_calls(ids: &[&str]) -> Message {
    Message {
        role: MessageRole::Assistant,
        content: ids
            .iter()
            .map(|id| ContentBlock::ToolUse {
                id: id.to_string(),
                name: "ask_user".to_string(),
                input: json!({}),
            })
            .collect(),
        batch: Some(1),
        turn: Some(1),
    }
}

fn tool_results(ids: &[&str]) -> Message {
    Message {
        role: MessageRole::Tool,
        content: ids
            .iter()
            .map(|id| ContentBlock::tool_result_ok(id.to_string(), "ok"))
            .collect(),
        batch: Some(1),
        turn: Some(1),
    }
}

fn user(text: &str) -> Message {
    Message {
        role: MessageRole::User,
        content: vec![ContentBlock::Text {
            text: text.to_string(),
        }],
        batch: Some(2),
        turn: None,
    }
}

fn result_ids(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .filter(|m| m.role == MessageRole::Tool)
        .flat_map(|m| {
            m.content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::ToolResult { tool_use_id, .. } => Some(tool_use_id.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// 损伤轮：assistant 2 calls 只有 1 个响应，后被 user 封死 → user 前补合成结果
#[test]
fn repairs_damaged_round_before_user_message() {
    let repaired = repair_tool_pairing(vec![
        user("开始"),
        assistant_tool_calls(&["call-a", "call-b"]),
        tool_results(&["call-b"]),
        user("继续"),
    ]);
    let ids = result_ids(&repaired);
    assert!(ids.iter().any(|i| i == "call-a"), "补齐 call-a：{ids:?}");
    assert_eq!(
        ids.iter().filter(|i| *i == "call-b").count(),
        1,
        "已有响应不重复"
    );
    // 合成消息插在"继续"之前
    let synthetic_pos = repaired
        .iter()
        .position(|m| {
            m.role == MessageRole::Tool
                && m.content.iter().any(|b| matches!(b, ContentBlock::ToolResult { tool_use_id, .. } if tool_use_id == "call-a"))
        })
        .expect("存在合成消息");
    let user_pos = repaired
        .iter()
        .position(|m| {
            m.role == MessageRole::User && {
                matches!(m.content.first(), Some(ContentBlock::Text { text }) if text == "继续")
            }
        })
        .expect("存在继续 user 消息");
    assert!(synthetic_pos < user_pos, "合成 tool 消息必须在 user 之前");
}

/// 末尾开放的 call_id（本轮挂起）不补合成结果——由 consume_and_replay 注入
#[test]
fn leaves_trailing_suspended_calls_untouched() {
    let repaired = repair_tool_pairing(vec![
        user("开始"),
        assistant_tool_calls(&["call-a"]),
        tool_results(&["call-a"]),
        assistant_tool_calls(&["call-suspend"]),
    ]);
    let ids = result_ids(&repaired);
    assert!(
        !ids.iter().any(|i| i == "call-suspend"),
        "末尾挂起不补：{ids:?}"
    );
}

/// 完整配对的历史不动
#[test]
fn keeps_intact_history_unchanged() {
    let original = vec![
        user("开始"),
        assistant_tool_calls(&["call-a"]),
        tool_results(&["call-a"]),
    ];
    let repaired = repair_tool_pairing(original.clone());
    assert_eq!(repaired.len(), original.len());
    assert_eq!(result_ids(&repaired), vec!["call-a".to_string()]);
}
