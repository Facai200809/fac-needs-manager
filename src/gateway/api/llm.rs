//! LLM 资源管理 API（学 fac-ai-rs ADR-033 数据库化：写侧）
//!
//! provider / model 双表管理；api-key 只写不读（DTO 回传 apiKeySet 布尔脱敏）。
//!
//! selfcheck:ignore-coverage —— 测试归口 src/test/gateway/llm_api.rs（CRUD/级联/脱敏/adapter 规则全覆盖）

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};

use crate::gateway::AppState;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::{llm_model, llm_provider};
use crate::shared::schema::api::{
    LlmAdapter, LlmModelIn, LlmModelOut, LlmModelUpdateIn, LlmProviderIn, LlmProviderOut,
    LlmProviderUpdateIn, ProbeModelsIn, ProbeModelsOut,
};

/// 实体 → DTO（api-key 脱敏为 apiKeySet）
fn to_provider_out(m: &llm_provider::Model) -> LlmProviderOut {
    LlmProviderOut {
        id: m.id,
        name: m.name.clone(),
        adapter: m.adapter.clone(),
        base_url: m.base_url.clone(),
        api_key_set: m.api_key.is_some() || m.api_key_env.is_some(),
        enabled: m.enabled,
        created_at: m.created_at,
        updated_at: m.updated_at,
    }
}

/// 实体 → DTO（provider 名联查填充）
async fn to_model_out(
    db: &sea_orm::DatabaseConnection,
    m: llm_model::Model,
) -> anyhow::Result<LlmModelOut> {
    let provider_name = llm_provider::Entity::find_by_id(m.provider_id)
        .one(db)
        .await?
        .map(|p| p.name)
        .unwrap_or_else(|| "未知".to_string());
    Ok(LlmModelOut {
        id: m.id,
        name: m.name.clone(),
        provider: provider_name,
        provider_id: m.provider_id,
        is_default: m.is_default,
        enabled: m.enabled,
        created_at: m.created_at,
        updated_at: m.updated_at,
    })
}

/// GET /api/llm/providers：provider 列表
pub async fn list_providers(
    State(state): State<AppState>,
) -> Result<Json<Vec<LlmProviderOut>>, (StatusCode, String)> {
    let rows = llm_provider::Entity::find()
        .order_by_asc(llm_provider::Column::CreatedAt)
        .all(&state.db)
        .await
        .map_err(internal)?;
    Ok(Json(rows.iter().map(to_provider_out).collect()))
}

/// POST /api/llm/providers：登记 provider（重名 409）
pub async fn create_provider(
    State(state): State<AppState>,
    Json(input): Json<LlmProviderIn>,
) -> Result<(StatusCode, Json<LlmProviderOut>), (StatusCode, String)> {
    if input.name.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "name 不能为空".to_string()));
    }
    // 通用协议适配器（openai/anthropic/ollama）必须显式 base_url；
    // 其余 genai 预设有内置默认 endpoint，base_url 可留空
    if input.adapter.requires_base_url() && input.base_url.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            format!(
                "adapter {} 为通用协议适配器，必须提供 base_url",
                input.adapter.as_lower_str()
            ),
        ));
    }
    let dup = llm_provider::Entity::find()
        .filter(llm_provider::Column::Name.eq(&input.name))
        .one(&state.db)
        .await
        .map_err(internal)?;
    if dup.is_some() {
        return Err((
            StatusCode::CONFLICT,
            format!("provider {} 已存在", input.name),
        ));
    }
    let now = now_millis();
    let active = llm_provider::ActiveModel {
        id: Set(next_id()),
        name: Set(input.name),
        adapter: Set(input.adapter.as_lower_str().to_string()),
        base_url: Set(input.base_url.trim().to_string()),
        api_key: Set(input.api_key),
        api_key_env: Set(input.api_key_env),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    };
    let row = active.insert(&state.db).await.map_err(internal)?;
    Ok((StatusCode::CREATED, Json(to_provider_out(&row))))
}

/// DELETE /api/llm/providers/{name}：删除 provider（应用层级联删其 models）
pub async fn delete_provider(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    let provider = llm_provider::Entity::find()
        .filter(llm_provider::Column::Name.eq(&name))
        .one(&state.db)
        .await
        .map_err(internal)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("provider {name} 不存在")))?;
    let txn = state.db.begin().await.map_err(internal)?;
    llm_model::Entity::delete_many()
        .filter(llm_model::Column::ProviderId.eq(provider.id))
        .exec(&txn)
        .await
        .map_err(internal)?;
    llm_provider::Entity::delete_by_id(provider.id)
        .exec(&txn)
        .await
        .map_err(internal)?;
    txn.commit().await.map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// GET /api/llm/models：model 列表（含 provider 名）
pub async fn list_models(
    State(state): State<AppState>,
) -> Result<Json<Vec<LlmModelOut>>, (StatusCode, String)> {
    let rows = llm_model::Entity::find()
        .order_by_asc(llm_model::Column::CreatedAt)
        .all(&state.db)
        .await
        .map_err(internal)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(to_model_out(&state.db, row).await.map_err(internal_any)?);
    }
    Ok(Json(out))
}

/// POST /api/llm/models：登记 model；isDefault=true 时清零其他默认
pub async fn create_model(
    State(state): State<AppState>,
    Json(input): Json<LlmModelIn>,
) -> Result<(StatusCode, Json<LlmModelOut>), (StatusCode, String)> {
    if input.name.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "name 不能为空".to_string()));
    }
    let provider = llm_provider::Entity::find()
        .filter(llm_provider::Column::Name.eq(&input.provider))
        .one(&state.db)
        .await
        .map_err(internal)?
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                format!("provider {} 未登记", input.provider),
            )
        })?;
    let dup = llm_model::Entity::find()
        .filter(llm_model::Column::Name.eq(&input.name))
        .one(&state.db)
        .await
        .map_err(internal)?;
    if dup.is_some() {
        return Err((StatusCode::CONFLICT, format!("model {} 已存在", input.name)));
    }
    let is_default = input.is_default.unwrap_or(false);
    let now = now_millis();
    let active = llm_model::ActiveModel {
        id: Set(next_id()),
        name: Set(input.name),
        provider_id: Set(provider.id),
        is_default: Set(is_default),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    };
    let row = active.insert(&state.db).await.map_err(internal)?;

    // 唯一默认不变式：新默认落库后清零其他行的 is_default
    if is_default {
        use sea_orm::QueryFilter as _;
        llm_model::Entity::update_many()
            .col_expr(
                llm_model::Column::IsDefault,
                sea_orm::sea_query::Expr::value(false),
            )
            .filter(llm_model::Column::Id.ne(row.id))
            .exec(&state.db)
            .await
            .map_err(internal)?;
    }
    Ok((
        StatusCode::CREATED,
        Json(to_model_out(&state.db, row).await.map_err(internal_any)?),
    ))
}

/// DELETE /api/llm/models/{name}
pub async fn delete_model(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    let row = llm_model::Entity::find()
        .filter(llm_model::Column::Name.eq(&name))
        .one(&state.db)
        .await
        .map_err(internal)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("model {name} 不存在")))?;
    llm_model::Entity::delete_by_id(row.id)
        .exec(&state.db)
        .await
        .map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// PUT /api/llm/providers/{name}：编辑 provider（name 不可改；key 传 None 保持不变）
pub async fn update_provider(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(input): Json<LlmProviderUpdateIn>,
) -> Result<Json<LlmProviderOut>, (StatusCode, String)> {
    // 通用协议适配器 base_url 校验（与登记一致）
    if input.adapter.requires_base_url() && input.base_url.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            format!(
                "adapter {} 为通用协议适配器，必须提供 base_url",
                input.adapter.as_lower_str()
            ),
        ));
    }
    let row = llm_provider::Entity::find()
        .filter(llm_provider::Column::Name.eq(&name))
        .one(&state.db)
        .await
        .map_err(internal)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("provider {name} 不存在")))?;
    // key 语义：None 保持不变；Some(空) 清除；Some(非空) 更新
    let mut api_key = row.api_key;
    let mut api_key_env = row.api_key_env;
    if let Some(k) = &input.api_key {
        api_key = if k.trim().is_empty() {
            None
        } else {
            Some(k.clone())
        };
    }
    if let Some(e) = &input.api_key_env {
        api_key_env = if e.trim().is_empty() {
            None
        } else {
            Some(e.clone())
        };
    }
    let active = llm_provider::ActiveModel {
        id: Set(row.id),
        adapter: Set(input.adapter.as_lower_str().to_string()),
        base_url: Set(input.base_url.trim().to_string()),
        api_key: Set(api_key),
        api_key_env: Set(api_key_env),
        updated_at: Set(now_millis()),
        ..Default::default()
    };
    let updated = active.update(&state.db).await.map_err(internal)?;
    Ok(Json(to_provider_out(&updated)))
}

/// PUT /api/llm/models/{name}：编辑 model（改名 / 换 provider / 设默认）
pub async fn update_model(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(input): Json<LlmModelUpdateIn>,
) -> Result<Json<LlmModelOut>, (StatusCode, String)> {
    if input.name.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "name 不能为空".to_string()));
    }
    let provider = llm_provider::Entity::find()
        .filter(llm_provider::Column::Name.eq(&input.provider))
        .one(&state.db)
        .await
        .map_err(internal)?
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                format!("provider {} 未登记", input.provider),
            )
        })?;
    // 改名时目标名不能与其他 model 冲突
    if input.name != name {
        let dup = llm_model::Entity::find()
            .filter(llm_model::Column::Name.eq(&input.name))
            .one(&state.db)
            .await
            .map_err(internal)?;
        if dup.is_some() {
            return Err((StatusCode::CONFLICT, format!("model {} 已存在", input.name)));
        }
    }
    let row = llm_model::Entity::find()
        .filter(llm_model::Column::Name.eq(&name))
        .one(&state.db)
        .await
        .map_err(internal)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("model {name} 不存在")))?;
    let is_default = input.is_default.unwrap_or(row.is_default);
    let active = llm_model::ActiveModel {
        id: Set(row.id),
        name: Set(input.name),
        provider_id: Set(provider.id),
        is_default: Set(is_default),
        updated_at: Set(now_millis()),
        ..Default::default()
    };
    let updated = active.update(&state.db).await.map_err(internal)?;
    // 唯一默认不变式：与登记路径一致
    if is_default {
        llm_model::Entity::update_many()
            .col_expr(
                llm_model::Column::IsDefault,
                sea_orm::sea_query::Expr::value(false),
            )
            .filter(llm_model::Column::Id.ne(updated.id))
            .exec(&state.db)
            .await
            .map_err(internal)?;
    }
    Ok(Json(
        to_model_out(&state.db, updated)
            .await
            .map_err(internal_any)?,
    ))
}

// ── 可用模型探测 ──

/// genai 预设 → OpenAI 兼容探测 base_url（base_url 缺省时的内置映射；
/// 不在映射内且未填 base_url 的适配器返回 400）
fn probe_base_url(adapter: LlmAdapter) -> Option<&'static str> {
    match adapter {
        LlmAdapter::DeepSeek => Some("https://api.deepseek.com/"),
        LlmAdapter::Zai => Some("https://api.z.ai/api/paas/v4/"),
        LlmAdapter::BigModel => Some("https://open.bigmodel.cn/api/paas/v4/"),
        LlmAdapter::Moonshot => Some("https://api.moonshot.cn/v1/"),
        LlmAdapter::Aliyun => Some("https://dashscope.aliyuncs.com/compatible-mode/v1/"),
        LlmAdapter::Xai => Some("https://api.x.ai/v1/"),
        LlmAdapter::Groq => Some("https://api.groq.com/openai/v1/"),
        LlmAdapter::Fireworks => Some("https://api.fireworks.ai/inference/v1/"),
        LlmAdapter::Together => Some("https://api.together.xyz/v1/"),
        LlmAdapter::OpenRouter => Some("https://openrouter.ai/api/v1/"),
        LlmAdapter::Aihubmix => Some("https://aihubmix.com/v1/"),
        LlmAdapter::Nebius => Some("https://api.studio.nebius.ai/v1/"),
        LlmAdapter::Anthropic => Some("https://api.anthropic.com/"),
        LlmAdapter::Ollama => Some("http://localhost:11434/"),
        LlmAdapter::OllamaCloud => Some("https://ollama.com/"),
        _ => None,
    }
}

/// 归一化 base_url：确保结尾有 `/`（与 agent 侧同语义；gateway 不依赖 agent，本地实现）
fn ensure_trailing_slash(raw: &str) -> String {
    let t = raw.trim();
    if t.ends_with('/') {
        t.to_string()
    } else {
        format!("{t}/")
    }
}

/// 探测 key 解析：api_key_env > api_key > provider 行内存储
async fn resolve_probe_key(
    state: &AppState,
    input: &ProbeModelsIn,
) -> Result<String, (StatusCode, String)> {
    if let Some(env_name) = input
        .api_key_env
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        return std::env::var(env_name.trim()).map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                format!("环境变量 {env_name} 未设置"),
            )
        });
    }
    if let Some(k) = input.api_key.as_deref().filter(|s| !s.trim().is_empty()) {
        return Ok(k.trim().to_string());
    }
    let Some(pname) = input.provider.as_deref().filter(|s| !s.trim().is_empty()) else {
        return Err((
            StatusCode::BAD_REQUEST,
            "请填写 API Key 或选择已登记的 provider".to_string(),
        ));
    };
    let row = llm_provider::Entity::find()
        .filter(llm_provider::Column::Name.eq(pname.trim()))
        .one(&state.db)
        .await
        .map_err(internal)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("provider {pname} 不存在")))?;
    if let Some(env_name) = &row.api_key_env {
        return std::env::var(env_name).map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                format!("环境变量 {env_name} 未设置"),
            )
        });
    }
    row.api_key.ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            format!("provider {pname} 未设置 API Key"),
        )
    })
}

/// POST /api/llm/probe-models：探测 provider 可用模型列表
///
/// OpenAI 兼容预设走 GET {base}models（Bearer）；anthropic 走 /v1/models（x-api-key）；
/// ollama 走 /api/tags；其余协议（gemini/vertex/bedrock 等）需显式 base_url 亦不支持时 400。
pub async fn probe_models(
    State(state): State<AppState>,
    Json(input): Json<ProbeModelsIn>,
) -> Result<Json<ProbeModelsOut>, (StatusCode, String)> {
    let api_key = resolve_probe_key(&state, &input).await?;
    let base = match input.base_url.trim().is_empty() {
        true => probe_base_url(input.adapter)
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    format!(
                        "adapter {} 无内置探测端点，请填写 Base URL",
                        input.adapter.as_lower_str()
                    ),
                )
            })?
            .to_string(),
        false => ensure_trailing_slash(&input.base_url),
    };

    let client = reqwest::Client::new();
    let (_url, req) = match input.adapter {
        // anthropic：/v1/models，key 走 header
        LlmAdapter::Anthropic => (
            format!("{base}v1/models"),
            client
                .get(format!("{base}v1/models"))
                .header("x-api-key", &api_key)
                .header("anthropic-version", "2023-06-01"),
        ),
        // 本地 ollama：/api/tags
        LlmAdapter::Ollama => (
            format!("{base}api/tags"),
            client.get(format!("{base}api/tags")),
        ),
        // ollama cloud 提供 OpenAI 兼容 /v1/models
        LlmAdapter::OllamaCloud => (
            format!("{base}v1/models"),
            client.get(format!("{base}v1/models")).bearer_auth(&api_key),
        ),
        // 其余按 OpenAI 兼容处理（deepseek/zai/bigmodel/... 均兼容）
        _ => (
            format!("{base}models"),
            client.get(format!("{base}models")).bearer_auth(&api_key),
        ),
    };
    let resp = req
        .send()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, format!("探测请求失败: {e}")))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err((
            StatusCode::BAD_GATEWAY,
            format!(
                "探测失败（HTTP {status}）：{}",
                body.chars().take(200).collect::<String>()
            ),
        ));
    }
    let v: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, format!("探测响应解析失败: {e}")))?;

    // 三种响应形状：OpenAI/anthropic {"data":[{"id":..}]}；ollama {"models":[{"name":..}]}
    let mut models: Vec<String> = match input.adapter {
        LlmAdapter::Ollama => v
            .get("models")
            .and_then(|d| d.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("name").and_then(|n| n.as_str()))
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default(),
        _ => v
            .get("data")
            .and_then(|d| d.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("id").and_then(|n| n.as_str()))
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default(),
    };
    models.sort();
    models.dedup();
    Ok(Json(ProbeModelsOut { models }))
}

/// 数据库错误 → 500
fn internal(e: sea_orm::DbErr) -> (StatusCode, String) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("数据库错误: {e}"),
    )
}

/// anyhow 错误 → 500
fn internal_any(e: anyhow::Error) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, format!("内部错误: {e}"))
}
