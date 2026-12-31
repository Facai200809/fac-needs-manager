//! 移动端点静态 token 中间件（ADR-017 决策 1）
//!
//! 仅 /api/mobile 路由组挂载（route_layer）：现有前端 API 本期不动。
//! token 缺省即禁用（cfg.gateway_api_token == None → 503）——避免
//! "忘配 token = 裸奔上线"的静默降级；token 不落日志（coding-rule §3 敏感信息红线）。

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::gateway::AppState;

/// 常量时间字节比较（防时序侧信道逐字节猜测 token）
fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// /api/mobile 路由组统一前置：校验 `Authorization: Bearer <token>`，
/// 与 cfg.gateway_api_token 常量时间比较；未配置 token → 503 全部拒绝；
/// 缺失/不匹配 → 401。
pub async fn require_api_token(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let Some(expected) = state
        .cfg
        .gateway_api_token
        .as_deref()
        .filter(|t| !t.is_empty())
    else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "移动端点未启用（未配置 [gateway] api-token）",
        )
            .into_response();
    };
    let provided = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);
    match provided {
        Some(token) if constant_time_eq(token, expected) => next.run(req).await,
        _ => (StatusCode::UNAUTHORIZED, "无效的访问令牌".to_string()).into_response(),
    }
}
