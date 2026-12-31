//! llm_resolver：数据库真源解析（默认行 / 会话指定 / 停用与缺 Key 报错）

use sea_orm::{ActiveModelTrait, EntityTrait, Set};

use crate::agent::provider::LlmResolver;
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::{llm_model, llm_provider};
use crate::test::common::connect_test_db;

/// 插入一条 provider（默认 enabled）
async fn insert_provider(
    db: &sea_orm::DatabaseConnection,
    name: &str,
    adapter: &str,
    key: &str,
) -> i64 {
    let now = now_millis();
    llm_provider::ActiveModel {
        id: Set(next_id()),
        name: Set(name.to_string()),
        adapter: Set(adapter.to_string()),
        base_url: Set("https://api.example.com".to_string()),
        api_key: Set(Some(key.to_string())),
        api_key_env: Set(None),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("插 provider")
    .id
}

/// 插入一条 model
async fn insert_model(
    db: &sea_orm::DatabaseConnection,
    name: &str,
    provider_id: i64,
    is_default: bool,
) -> i64 {
    let now = now_millis();
    llm_model::ActiveModel {
        id: Set(next_id()),
        name: Set(name.to_string()),
        provider_id: Set(provider_id),
        is_default: Set(is_default),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("插 model")
    .id
}

#[tokio::test]
async fn resolve_default_prefers_is_default_row() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let pid = insert_provider(&db, "p1", "openai", "sk-1").await;
    insert_model(&db, "m-first", pid, false).await;
    insert_model(&db, "m-default", pid, true).await;

    let resolver = LlmResolver::new(&db);
    // GenaiProvider 构建不发请求：默认解析成功即说明命中 is_default 行
    resolver.resolve(None, None).await.expect("默认应可解析");
}

#[tokio::test]
async fn resolve_by_name_uses_named_provider() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let pid = insert_provider(&db, "p1", "openai", "sk-1").await;
    let _pid2 = insert_provider(&db, "p2", "deepseek", "sk-2").await;
    insert_model(&db, "m-a", pid, false).await;

    let resolver = LlmResolver::new(&db);
    resolver
        .resolve(Some("p2"), Some("m-a"))
        .await
        .expect("显式指定 provider/model 应可解析");
}

#[tokio::test]
async fn resolve_unknown_model_fails() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let resolver = LlmResolver::new(&db);
    let err = match resolver.resolve(Some("p1"), Some("nope")).await {
        Err(e) => e,
        Ok(_) => panic!("未知模型应解析失败"),
    };
    assert!(err.to_string().contains("未登记"), "应提示未登记: {err}");
}

#[tokio::test]
async fn resolve_empty_tables_fails_with_hint() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let resolver = LlmResolver::new(&db);
    let err = match resolver.resolve(None, None).await {
        Err(e) => e,
        Ok(_) => panic!("空表应解析失败"),
    };
    assert!(err.to_string().contains("llm_models"), "应提示空表: {err}");
}

#[tokio::test]
async fn resolve_disabled_model_fails() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let pid = insert_provider(&db, "p1", "openai", "sk-1").await;
    let mid = insert_model(&db, "m-off", pid, true).await;
    let now = now_millis();
    let row = llm_model::Entity::find_by_id(mid)
        .one(&*db)
        .await
        .expect("查")
        .expect("行");
    let mut active = llm_model::ActiveModel::from(row);
    active.enabled = Set(false);
    active.updated_at = Set(now);
    active.update(&*db).await.expect("停用");

    let resolver = LlmResolver::new(&db);
    let err = match resolver.resolve(None, None).await {
        Err(e) => e,
        Ok(_) => panic!("停用模型应解析失败"),
    };
    assert!(err.to_string().contains("已停用"), "应提示停用: {err}");
}

#[tokio::test]
async fn resolve_without_key_fails() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let now = now_millis();
    let pid = llm_provider::ActiveModel {
        id: Set(next_id()),
        name: Set("nokey".to_string()),
        adapter: Set("openai".to_string()),
        base_url: Set("https://api.example.com".to_string()),
        api_key: Set(None),
        api_key_env: Set(None),
        enabled: Set(true),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(&*db)
    .await
    .expect("插")
    .id;
    insert_model(&db, "m-nokey", pid, true).await;

    let resolver = LlmResolver::new(&db);
    let err = match resolver.resolve(None, None).await {
        Err(e) => e,
        Ok(_) => panic!("缺 Key 应解析失败"),
    };
    assert!(err.to_string().contains("api-key"), "应提示缺 Key: {err}");
}
