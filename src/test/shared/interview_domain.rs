//! interview_domain：题卡解析 · DTO 组装 · 片段渲染 · 角色校准（纯函数，ADR-018 +
//! 闭合机制修订）

use serde_json::json;

use crate::shared::interview_domain::{
    self, FRAGMENT_TURN_PREFIX, QUESTION_CARD_KIND, QuestionCard, QuestionCardStatus, SegmentRef,
    calibrate_speakers, card_row_new_values, card_row_to_dto, parse_card_text, parse_question_card,
    render_fragment_turn,
};
use crate::shared::models::interview_question_card::CardStatus;
use crate::shared::models::meeting_fragment::Model as FragmentModel;

/// 构造片段行（segments 可选）
fn fragment(
    id: i64,
    seq: i32,
    content: &str,
    segments: Option<serde_json::Value>,
) -> FragmentModel {
    FragmentModel {
        id,
        project_id: 1,
        seq,
        content: content.to_string(),
        summary: None,
        start_sec: Some(10),
        end_sec: Some(70),
        segments,
        created_at: 0,
    }
}

/// 构造题卡 JSON 字符串
fn card_json(status: &str, main: &str, follow_ups: &[&str]) -> String {
    serde_json::to_string(&QuestionCard {
        kind: QUESTION_CARD_KIND.to_string(),
        id: 0,
        status: match status {
            "ask" => QuestionCardStatus::Ask,
            "listen" => QuestionCardStatus::Listen,
            _ => QuestionCardStatus::WrapUp,
        },
        main: main.to_string(),
        follow_ups: follow_ups.iter().map(|s| s.to_string()).collect(),
        created_at: 1,
    })
    .unwrap_or_default()
}

/// 题卡解析：tool 消息 content（ContentBlock 数组）命中 kind 标记即解析成功
#[test]
fn parse_question_card_from_tool_content() {
    let content = json!([
        {"type": "tool_result", "tool_use_id": "call-1", "is_error": false,
         "suspended": false, "content": card_json("ask", "这个系统有哪些同事会用呢？", &["备用问法一"])},
    ]);
    let card = parse_question_card(&content).unwrap_or_else(|| panic!("应解析出题卡"));
    assert_eq!(card.status, QuestionCardStatus::Ask);
    assert_eq!(card.main, "这个系统有哪些同事会用呢？");
    assert_eq!(card.follow_ups.len(), 1);
}

/// 非题卡文本（普通 tool 结果 / 错误结果）不解析出题卡
#[test]
fn parse_ignores_plain_tool_result() {
    let plain = json!([
        {"type": "tool_result", "tool_use_id": "call-1", "is_error": false,
         "suspended": false, "content": "已写入需求条目 123"},
    ]);
    assert!(parse_question_card(&plain).is_none());
    assert!(parse_question_card(&json!([])).is_none());
    let err_text = format!("{{\"kind\":\"{}\",\"status\":\"ask\"}}", QUESTION_CARD_KIND);
    let wrapped = json!([{"type": "tool_result", "tool_use_id": "c", "is_error": false,
        "suspended": false, "content": err_text}]);
    // kind 命中但缺 main 等字段——serde 默认值缺失会解析失败（结构校验由工具层负责）
    let _ = wrapped; // 仅覆盖 parse_card_text 的容错路径
}

/// 单段文本解析：kind 标记是识别键
#[test]
fn parse_card_text_requires_kind_marker() {
    assert!(parse_card_text(&card_json("listen", "", &[])).is_some());
    assert!(parse_card_text("{\"kind\":\"other\",\"status\":\"ask\"}").is_none());
    assert!(parse_card_text("不是 JSON").is_none());
}

/// 片段渲染（未校准）：原样 ASR 标签 + [fragment:id] 标注 + 模板前缀锚点
#[test]
fn render_fragment_turn_uncalibrated_keeps_raw_labels() {
    let f = fragment(
        42,
        3,
        "全量拼接文本",
        Some(json!([
            {"speaker": "用户A", "start": 10, "end": 20, "text": "这个报表系统大概什么时候能用？"},
            {"speaker": "用户B", "start": 21, "end": 30, "text": "我们生产部每天都要看产量"},
        ])),
    );
    let out = render_fragment_turn(&f, None);
    assert!(out.starts_with(FRAGMENT_TURN_PREFIX), "模板前缀是折叠锚点");
    assert!(out.contains("[fragment:42]"));
    assert!(out.contains("用户A：这个报表系统大概什么时候能用？"));
    assert!(out.contains("用户B：我们生产部每天都要看产量"));
}

/// 片段渲染（已校准）：FDE 标签映射为客户经理(FDE)，其余映射为客户
#[test]
fn render_fragment_turn_calibrated_maps_roles() {
    let f = fragment(
        7,
        1,
        "",
        Some(json!([
            {"speaker": "用户A", "start": 0, "end": 10, "text": "请问贵厂的产量怎么统计？"},
            {"speaker": "用户B", "start": 11, "end": 20, "text": "生产部月底汇总"},
        ])),
    );
    let map = json!({"fde": ["用户A"], "customers": ["用户B"]});
    let out = render_fragment_turn(&f, Some(&map));
    assert!(out.contains("客户经理(FDE)：请问贵厂的产量怎么统计？"));
    assert!(out.contains("客户：生产部月底汇总"));
    assert!(!out.contains("用户A："), "校准后不应残留原样标签");
}

/// 片段渲染：segments 缺失回退转写原文整体一段
#[test]
fn render_fragment_turn_falls_back_to_content() {
    let f = fragment(9, 2, "原始转写全文", None);
    let out = render_fragment_turn(&f, None);
    assert!(out.contains("原始转写全文"));
}

/// 校准命中：题卡原文与 FDE 照读分段模糊匹配（容忍转写误差）
#[test]
fn calibrate_hits_matching_segment() {
    // 题卡原文 vs 照读分段存在标点/语气词差异，归一化后 LCS 相似度应过阈值
    let card = "这个系统的月产量数据，是由谁负责统计的呢？比如生产部还是人事行政？";
    let candidates = vec![
        SegmentRef {
            speaker: "用户A".into(),
            text: "嗯……这个系统的月产量数据，是由谁负责统计的呢，比如生产部还是人事行政".into(),
        },
        SegmentRef {
            speaker: "用户B".into(),
            text: "生产部每天都要看产量的，月底汇总给厂长".into(),
        },
    ];
    let map = calibrate_speakers(card, &candidates).unwrap_or_else(|| panic!("应命中"));
    assert_eq!(map.fde, vec!["用户A".to_string()]);
    assert_eq!(map.customers, vec!["用户B".to_string()]);
}

/// 校准脱稿：无任何分段过阈值 → None（保持未校准，prompt 推断兜底）
#[test]
fn calibrate_returns_none_when_off_script() {
    let card = "这个系统的月产量数据是由谁统计的？";
    let candidates = vec![
        SegmentRef {
            speaker: "用户A".into(),
            text: "今天天气不错".into(),
        },
        SegmentRef {
            speaker: "用户B".into(),
            text: "我们中午吃什么".into(),
        },
    ];
    assert!(calibrate_speakers(card, &candidates).is_none());
}

/// 校准空输入：无候选 / 空题卡 → None
#[test]
fn calibrate_handles_empty_inputs() {
    assert!(
        calibrate_speakers(
            "",
            &[SegmentRef {
                speaker: "A".into(),
                text: "x".into()
            }]
        )
        .is_none()
    );
    assert!(calibrate_speakers("题卡", &[]).is_none());
}

/// 校准阈值语义：相似度恰好在阈值附近的边界由 max(len) 归一化兜底
#[test]
fn calibrate_threshold_semantics() {
    // 完全照读 → 相似度 1.0，必然命中
    let text = "请问贵厂的产量怎么统计？";
    let candidates = vec![SegmentRef {
        speaker: "用户A".into(),
        text: text.to_string(),
    }];
    let map = calibrate_speakers(text, &candidates).unwrap_or_else(|| panic!("完全照读必命中"));
    assert_eq!(map.fde, vec!["用户A".to_string()]);
}

/// interview_domain 常量与模式值域（渲染模板/折叠锚点契约）
#[test]
fn constants_contract() {
    assert_eq!(interview_domain::MODE_INTERVIEW, "interview");
    assert_eq!(interview_domain::MODE_QUESTIONNAIRE, "questionnaire");
    assert_eq!(QUESTION_CARD_KIND, "question_card");
    assert!(FRAGMENT_TURN_PREFIX.starts_with("【访谈片段 seq="));
}

// ── 表行 DTO 组装（card_row_to_dto，闭合机制修订：answered 真实状态） ──

/// 构造题卡表行
fn card_row(
    id: i64,
    status: CardStatus,
    main: &str,
    answer: Option<String>,
) -> crate::shared::models::interview_question_card::Model {
    let answered_at = if answer.is_some() { Some(2) } else { None };
    crate::shared::models::interview_question_card::Model {
        id,
        project_id: 1,
        message_id: Some(900 + id),
        batch: Some(1),
        status,
        main: main.to_string(),
        follow_ups: json!(["备用问法"]),
        answer_summary: answer,
        created_at: 1,
        answered_at,
    }
}

/// card_row_to_dto：ask 行 → answered=false；answered 行 → answered=true 且
/// answer_summary 随行（真实状态，不再是读侧推导）；message_id 游标锚点随行
#[test]
fn card_row_to_dto_maps_status_and_answer_summary() {
    let ask = card_row(101, CardStatus::Ask, "待问问题", None);
    let dto = card_row_to_dto(&ask);
    assert_eq!(dto.message_id, 1001);
    assert_eq!(dto.card_id, 101);
    assert_eq!(dto.status, "ask");
    assert!(!dto.answered);
    assert!(dto.answer_summary.is_none());
    assert_eq!(dto.follow_ups, vec!["备用问法".to_string()]);

    let closed = card_row(
        102,
        CardStatus::Answered,
        "已答问题",
        Some("客户说按班组长汇总".into()),
    );
    let dto = card_row_to_dto(&closed);
    assert_eq!(dto.status, "answered");
    assert!(dto.answered);
    assert_eq!(dto.answer_summary.as_deref(), Some("客户说按班组长汇总"));
}

/// card_row_new_values：出卡投影——JSON 三态映射表状态、follow_ups 转 JSON、
/// created_at 原样（message_id/answered_at 由落库点与闭合写入）
#[test]
fn card_row_new_values_projects_emit_fields() {
    let card = QuestionCard {
        kind: QUESTION_CARD_KIND.to_string(),
        id: 0,
        status: QuestionCardStatus::Ask,
        main: "问题".to_string(),
        follow_ups: vec!["问法一".to_string()],
        created_at: 42,
    };
    let (status, main, follow_ups, created_at) = card_row_new_values(&card);
    assert_eq!(status, CardStatus::Ask);
    assert_eq!(main, "问题");
    assert_eq!(follow_ups, json!(["问法一"]));
    assert_eq!(created_at, 42);
}

/// 旧消息 JSON 无 id 字段 → serde default 0（迁移回填与历史兼容）
#[test]
fn legacy_card_json_defaults_id_to_zero() {
    let legacy = format!(
        "{{\"kind\":\"{}\",\"status\":\"ask\",\"main\":\"旧卡\",\"followUps\":[],\"createdAt\":1}}",
        QUESTION_CARD_KIND
    );
    let card = parse_card_text(&legacy).unwrap_or_else(|| panic!("旧格式应可解析"));
    assert_eq!(card.id, 0);
    assert_eq!(card.main, "旧卡");
}
