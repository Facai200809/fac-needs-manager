//! gateway：路由装配 + AppState

pub mod api;
pub mod auth;
pub mod sse;

use std::sync::Arc;

use axum::Router;
use axum::middleware;
use axum::routing::{get, post};
use sea_orm::DatabaseConnection;

use crate::shared::config::AppConfig;
use crate::shared::queue::JobQueue;

/// 应用状态（Arc 字段保证 Clone）
#[derive(Clone)]
pub struct AppState {
    pub db: DatabaseConnection,
    /// 入队只经 trait（domain-extra-rule §1）
    pub queue: Arc<dyn JobQueue>,
    pub cfg: Arc<AppConfig>,
}

/// 装配路由
pub fn build_router(state: AppState) -> Router {
    // 移动端点组（ADR-017 决策 1，token 强制）：片段上行 / 问卷专用 SSE /
    // 条目级答卷提交（与前端同 handler 同收口点，零包装）
    let mobile = Router::new()
        .route("/projects", get(api::projects::list_projects))
        .route(
            "/projects/{id}/meeting/transcript",
            post(api::meeting::ingest_transcript),
        )
        .route(
            "/projects/{id}/interview/report",
            post(api::interview::ingest_report),
        )
        .route(
            "/projects/{id}/interview/recording",
            post(api::interview::upload_recording).layer(axum::extract::DefaultBodyLimit::max(
                api::interview::RECORDING_CHUNK_MAX_BYTES,
            )),
        )
        .route(
            "/projects/{id}/interview/questions",
            get(api::interview::list_question_cards),
        )
        .route(
            "/projects/{id}/stream/questionnaires",
            get(sse::questionnaire_stream),
        )
        .route(
            "/projects/{id}/stream/questions",
            get(sse::question_card_stream),
        )
        .route(
            "/projects/{id}/questionnaires/{round_id}/submit",
            post(api::questionnaire::submit_answers),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_api_token,
        ));
    Router::new()
        .route(
            "/api/projects",
            post(api::projects::create_project).get(api::projects::list_projects),
        )
        .route(
            "/api/projects/{id}",
            get(api::projects::get_project)
                .put(api::projects::update_project)
                .delete(api::projects::delete_project),
        )
        .route(
            "/api/projects/{id}/chat",
            post(api::chat::post_chat).get(api::chat::list_chat),
        )
        .route(
            "/api/projects/{id}/questionnaires",
            get(api::questionnaire::list_questionnaires),
        )
        .route(
            "/api/projects/{id}/questionnaires/{round_id}",
            get(api::questionnaire::get_questionnaire),
        )
        .route(
            "/api/projects/{id}/questionnaires/{round_id}/submit",
            post(api::questionnaire::submit_answers),
        )
        .route(
            "/api/projects/{id}/requirements",
            get(api::requirements::list_requirements),
        )
        .route(
            "/api/projects/{id}/requirements/{rid}/confirm",
            post(api::requirements::confirm_requirement),
        )
        .route(
            "/api/projects/{id}/requirements/{rid}/rollback",
            post(api::requirements::rollback_requirement),
        )
        .route(
            "/api/projects/{id}/requirements/{rid}/retire",
            post(api::requirements::retire_requirement),
        )
        .route(
            "/api/projects/{id}/artifacts",
            get(api::artifacts::list_artifacts),
        )
        .route("/api/projects/{id}/audits", get(api::audits::list_audits))
        .route(
            "/api/projects/{id}/audits/{aid}",
            get(api::audits::get_audit),
        )
        .route(
            "/api/projects/{id}/gaps/{gap_id}/close",
            post(api::audits::close_gap),
        )
        .route(
            "/api/projects/{id}/artifacts/{aid}/file",
            get(api::artifacts::get_artifact_file),
        )
        .route(
            "/api/projects/{id}/prototype",
            post(api::prototype::generate_prototype),
        )
        .route(
            "/api/projects/{id}/artifacts/{aid}/preview/{*path}",
            get(api::prototype::preview_artifact_dir),
        )
        .route(
            "/api/projects/{id}/requirements/{rid}",
            get(api::requirements::get_requirement),
        )
        .route(
            "/api/projects/{id}/baselines",
            get(api::baselines::list_baselines),
        )
        .route(
            "/api/projects/{id}/baselines/active",
            get(api::baselines::get_active_baseline),
        )
        .route(
            "/api/projects/{id}/baselines/seal-blocked",
            get(api::baselines::get_seal_blocked),
        )
        .route(
            "/api/projects/{id}/baselines/{bid}",
            get(api::baselines::get_baseline),
        )
        .route("/api/projects/{id}/stream", get(sse::stream))
        // 题卡双通道 web 侧挂载（ADR-018）：与 /api/mobile 同 handler 同收口点，
        // 前端同源访问免 token（web 路由组与其余 /api 端点鉴权口径一致）
        .route(
            "/api/projects/{id}/interview/questions",
            get(api::interview::list_question_cards),
        )
        .route(
            "/api/projects/{id}/stream/questions",
            get(sse::question_card_stream),
        )
        .route(
            "/api/llm/providers",
            get(api::llm::list_providers).post(api::llm::create_provider),
        )
        .route(
            "/api/llm/providers/{name}",
            axum::routing::put(api::llm::update_provider).delete(api::llm::delete_provider),
        )
        .route(
            "/api/llm/models",
            get(api::llm::list_models).post(api::llm::create_model),
        )
        .route(
            "/api/llm/models/{name}",
            axum::routing::put(api::llm::update_model).delete(api::llm::delete_model),
        )
        .route(
            "/api/llm/probe-models",
            axum::routing::post(api::llm::probe_models),
        )
        .nest("/api/mobile", mobile)
        .with_state(state)
}
