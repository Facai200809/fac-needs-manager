//! llm_adapter：LlmAdapter 枚举（genai 预设对齐）的序列化与 base_url 规则

use crate::shared::schema::api::LlmAdapter;

/// 全部预设 lower-str 往返一致，且 genai 能解析（对齐不漂移）
#[test]
fn round_trip_all_presets() {
    for a in LlmAdapter::ALL {
        let s = a.as_lower_str();
        assert_eq!(
            LlmAdapter::from_lower_str(s).as_ref(),
            Some(a),
            "lower-str 往返失败: {s}"
        );
        assert!(
            genai::adapter::AdapterKind::from_lower_str(s).is_some(),
            "genai 不支持预设 {s}（版本漂移？）"
        );
    }
}

/// 通用协议适配器才要求 base_url
#[test]
fn requires_base_url_only_for_generic() {
    for a in LlmAdapter::ALL {
        let expected = matches!(
            a,
            LlmAdapter::OpenAi | LlmAdapter::Anthropic | LlmAdapter::Ollama
        );
        assert_eq!(
            a.requires_base_url(),
            expected,
            "{} 的 requires_base_url 不符",
            a.as_lower_str()
        );
    }
}

/// 未知值解析返回 None（不做模糊匹配）
#[test]
fn unknown_adapter_rejected() {
    assert!(LlmAdapter::from_lower_str("not-a-preset").is_none());
    assert!(LlmAdapter::from_lower_str("OpenAI").is_none(), "区分大小写");
}
