//! llm_api：LLM 资源管理端点（/api/llm/providers · /api/llm/models）

use axum::body::Body;
use axum::http::Request;
use tower::ServiceExt;

use crate::gateway::{AppState, build_router};
use crate::shared::queue::pg_queue;
use crate::test::common::connect_test_db;

/// 装配测试路由（LLM API 不依赖 cfg，test_cfg 仅占位）
fn test_app(db: sea_orm::DatabaseConnection) -> axum::Router {
    build_router(AppState {
        db: db.clone(),
        queue: pg_queue(db),
        cfg: crate::test::common::test_cfg(std::env::temp_dir()),
    })
}

/// POST /api/llm/providers：创建 → 重复 409 → 列表脱敏 → 删除级联 models
#[tokio::test]
async fn provider_crud_with_cascade() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let router = test_app(db.clone());

    // 创建
    let resp = router
        .clone()
        .oneshot(
        Request::builder()
            .method("POST")
            .uri("/api/llm/providers")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"name":"deepseek","adapter":"deepseek","baseUrl":"https://api.deepseek.com","apiKey":"sk-x"}"#,
            ))
            .expect("请求"),
        )
        .await
    .expect("请求");
    assert_eq!(resp.status(), 201);

    // 重复名 409
    let resp = router
        .clone()
        .oneshot(
        Request::builder()
            .method("POST")
            .uri("/api/llm/providers")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"name":"deepseek","adapter":"deepseek","baseUrl":"https://api.deepseek.com"}"#,
            ))
            .expect("请求"),
        )
        .await
    .expect("请求");
    assert_eq!(resp.status(), 409);

    // 登记 model 后删 provider → 级联删 model
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/llm/models")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"name":"deepseek-chat","provider":"deepseek","isDefault":true}"#,
                ))
                .expect("请求"),
        )
        .await
        .expect("请求");
    assert_eq!(resp.status(), 201);

    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/llm/providers/deepseek")
                .body(Body::empty())
                .expect("请求"),
        )
        .await
        .expect("请求");
    assert_eq!(resp.status(), 204);

    use sea_orm::EntityTrait;
    assert!(
        crate::shared::models::llm_model::Entity::find()
            .one(&*db)
            .await
            .expect("查")
            .is_none(),
        "删除 provider 应级联清空其 models"
    );
}

/// POST /api/llm/models：默认标记互斥（后设默认清零其他）；provider 不存在 400
#[tokio::test]
async fn model_default_exclusive_and_provider_validation() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let router = test_app(db.clone());

    let post = |body: &'static str, uri: &'static str| {
        router.clone().oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("content-type", "application/json")
                .body(Body::from(body))
                .expect("构建请求"),
        )
    };

    let resp = post(
        r#"{"name":"p1","adapter":"openai","baseUrl":"https://api.openai.com/v1"}"#,
        "/api/llm/providers",
    )
    .await
    .expect("请求");
    assert_eq!(resp.status(), 201);

    let resp = post(
        r#"{"name":"m1","provider":"p1","isDefault":true}"#,
        "/api/llm/models",
    )
    .await
    .expect("请求");
    assert_eq!(resp.status(), 201);
    let resp = post(
        r#"{"name":"m2","provider":"p1","isDefault":true}"#,
        "/api/llm/models",
    )
    .await
    .expect("请求");
    assert_eq!(resp.status(), 201);

    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    let defaults = crate::shared::models::llm_model::Entity::find()
        .filter(crate::shared::models::llm_model::Column::IsDefault.eq(true))
        .all(&*db)
        .await
        .expect("查默认行");
    assert_eq!(defaults.len(), 1, "isDefault 应互斥");
    assert_eq!(defaults[0].name, "m2", "后设默认应生效");

    // provider 不存在 400
    let resp = post(r#"{"name":"m3","provider":"ghost"}"#, "/api/llm/models")
        .await
        .expect("请求");
    assert_eq!(resp.status(), 400);
}

/// adapter 枚举与 base_url 条件必填：
/// - 通用协议适配器（openai）缺 baseUrl → 400
/// - genai 预设（bigmodel/zai）baseUrl 可省略（serde default 空串）→ 201
/// - 非法 adapter 值 → 422（serde 反序列化拒绝）
#[tokio::test]
async fn adapter_enum_and_base_url_rule() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let router = test_app(db.clone());

    let post = |body: &'static str| {
        router.clone().oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/llm/providers")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .expect("构建请求"),
        )
    };

    // 通用协议适配器（openai）缺 baseUrl → 400
    let resp = post(r#"{"name":"no-url","adapter":"openai"}"#)
        .await
        .expect("请求");
    assert_eq!(resp.status(), 400, "openai 缺 baseUrl 应 400");

    // 预设适配器省略 baseUrl → 201，落库为空串；出参回传枚举 lower-str
    let resp = post(r#"{"name":"zhipu","adapter":"bigmodel","apiKey":"k"}"#)
        .await
        .expect("请求");
    assert_eq!(resp.status(), 201, "bigmodel 预设缺省 baseUrl 应 201");
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let out: crate::shared::schema::api::LlmProviderOut =
        serde_json::from_slice(&body).expect("解析出参");
    assert_eq!(out.adapter, "bigmodel");
    assert_eq!(out.base_url, "");

    // 非法 adapter → 422（枚举反序列化失败）
    let resp = post(r#"{"name":"bad","adapter":"not-a-preset","baseUrl":"https://x"}"#)
        .await
        .expect("请求");
    assert_eq!(resp.status(), 422, "未知 adapter 应 422");
}

/// GET 列表端点：provider 出参 apiKeySet 脱敏布尔（不回明文），model 联查 provider 逻辑名
#[tokio::test]
async fn list_endpoints_shape() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let router = test_app(db.clone());

    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/llm/providers")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"name":"list-p","adapter":"bigmodel","apiKey":"sk-secret"}"#,
                ))
                .expect("构建请求"),
        )
        .await
        .expect("请求");
    assert_eq!(resp.status(), 201);
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/llm/models")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"list-m","provider":"list-p"}"#))
                .expect("构建请求"),
        )
        .await
        .expect("请求");
    assert_eq!(resp.status(), 201);

    // providers 列表：脱敏布尔而非明文
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/llm/providers")
                .body(Body::empty())
                .expect("构建请求"),
        )
        .await
        .expect("请求");
    assert_eq!(resp.status(), 200);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let text = String::from_utf8_lossy(&body);
    assert!(!text.contains("sk-secret"), "provider 列表不得回明文 key");
    let providers: Vec<crate::shared::schema::api::LlmProviderOut> =
        serde_json::from_slice(&body).expect("解析出参");
    let p = providers
        .iter()
        .find(|x| x.name == "list-p")
        .expect("应有 list-p");
    assert!(p.api_key_set, "设了 key 应脱敏为 apiKeySet=true");

    // models 列表：联查 provider 逻辑名
    let resp = router
        .oneshot(
            Request::builder()
                .uri("/api/llm/models")
                .body(Body::empty())
                .expect("构建请求"),
        )
        .await
        .expect("请求");
    assert_eq!(resp.status(), 200);
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("读响应体");
    let models: Vec<crate::shared::schema::api::LlmModelOut> =
        serde_json::from_slice(&body).expect("解析出参");
    let m = models
        .iter()
        .find(|x| x.name == "list-m")
        .expect("应有 list-m");
    assert_eq!(m.provider, "list-p", "model 出参应联查 provider 逻辑名");
}
