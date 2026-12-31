//! agent/prototype_build 工具：未注入配置报错 / 构建成功 / 构建失败回环（假 npm 注入）

use serde_json::json;

use crate::agent::tools::{ToolContext, ToolRegistry};
use crate::test::common::{cleanup_dir, make_fake_npm, npm_cfg};

fn ctx(workspace: std::path::PathBuf, npm_path: &str) -> ToolContext {
    ToolContext {
        session_id: "s-test".to_string(),
        project_id: 1,
        workspace,
        batch: 1,
        turn: 1,
        db: None,
        run_id: None,
        llm: None,
        prototype_build: Some(npm_cfg(npm_path, 30)),
    }
}

/// prototype 模式 registry 双件：workspace_files + prototype_build（ADR-024）
#[test]
fn prototype_registry_has_build_tool() {
    let reg = ToolRegistry::prototype();
    assert!(reg.get("workspace_files").is_some());
    assert!(reg.get("prototype_build").is_some(), "应注册构建工具");
    let spec = reg
        .get("prototype_build")
        .expect("工具应存在")
        .spec();
    assert_eq!(spec.name, "prototype_build");
    assert!(
        spec.input_schema["properties"].as_object().unwrap().is_empty(),
        "模型零传参：input_schema 无属性"
    );
}

/// 未注入构建配置 → error 结果（不 panic，纯内存单测场景）
#[tokio::test]
async fn prototype_build_errors_without_cfg_injection() {
    let root = std::env::temp_dir().join(format!("fde-proto-build-nocfg-{}", std::process::id()));
    let ctx = ToolContext {
        session_id: "s-test".to_string(),
        project_id: 1,
        workspace: root.clone(),
        batch: 1,
        turn: 1,
        db: None,
        run_id: None,
        llm: None,
        prototype_build: None,
    };
    let res = ToolRegistry::prototype()
        .get("prototype_build")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(res.is_error, "未注入应返回 error 结果");
    assert!(
        res.content.contains("prototype_build"),
        "报错应可行动: {}",
        res.content
    );
    cleanup_dir(&root);
}

/// 构建成功 → ok 结果（含构建输出留痕），cwd 钉死 prototype_work
#[tokio::test]
async fn prototype_build_success_returns_output() {
    let (script, npm_root) = make_fake_npm("tool-ok", "#!/bin/sh\necho vite-built-ok\n");
    let root = std::env::temp_dir().join(format!("fde-proto-build-ok-{}", std::process::id()));
    std::fs::create_dir_all(root.join("prototype_work")).expect("建 prototype_work cwd");
    let ctx = ctx(root.clone(), &script.display().to_string());

    let res = ToolRegistry::prototype()
        .get("prototype_build")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(!res.is_error, "构建成功应 ok: {}", res.content);
    assert!(res.content.contains("构建成功"), "应含成功标记: {}", res.content);
    assert!(
        res.content.contains("vite-built-ok"),
        "应含输出尾部: {}",
        res.content
    );

    cleanup_dir(&root);
    cleanup_dir(&npm_root);
}

/// 构建失败 → error 结果（报错尾部回喂模型，驱动修复回环）
#[tokio::test]
async fn prototype_build_error_feeds_back_tail() {
    let (script, npm_root) =
        make_fake_npm("tool-fail", "#!/bin/sh\necho 'TS2304: x not found' >&2\nexit 2\n");
    let root = std::env::temp_dir().join(format!("fde-proto-build-fail-{}", std::process::id()));
    std::fs::create_dir_all(root.join("prototype_work")).expect("建 prototype_work cwd");
    let ctx = ctx(root.clone(), &script.display().to_string());

    let res = ToolRegistry::prototype()
        .get("prototype_build")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(res.is_error, "编译报错应 error 结果");
    assert!(
        res.content.contains("TS2304"),
        "报错尾部应回喂: {}",
        res.content
    );

    cleanup_dir(&root);
    cleanup_dir(&npm_root);
}

/// 长报错截断：TS 首轮报错上百条，回喂内容必须 ≤6000 字符（上下文爆炸防护）
#[tokio::test]
async fn prototype_build_truncates_long_error_tail() {
    let (script, npm_root) = make_fake_npm(
        "tool-long-err",
        "#!/bin/sh\ni=0\nwhile [ $i -lt 900 ]; do echo \"TS-error-line-$i-xxxxxxxx\"; i=$((i+1)); done\nexit 1\n",
    );
    let root = std::env::temp_dir().join(format!("fde-proto-build-long-{}", std::process::id()));
    std::fs::create_dir_all(root.join("prototype_work")).expect("建 prototype_work cwd");
    let ctx = ctx(root.clone(), &script.display().to_string());

    let res = ToolRegistry::prototype()
        .get("prototype_build")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(res.is_error, "长报错仍是 error 结果");

    let chars = res.content.chars().count();
    // 6000 尾部 + 工具提示与 npm 命令/退出码两段固定前缀（未截断时约 1.8 万字符）
    assert!(chars <= 6300, "报错尾部应截断至 ≤6000 字符，实际 {chars}");
    assert!(
        res.content.contains("TS-error-line-899"),
        "应保留尾部（最后一条报错）"
    );
    assert!(
        !res.content.contains("TS-error-line-0-"),
        "头部报错应被截断丢弃"
    );

    cleanup_dir(&root);
    cleanup_dir(&npm_root);
}
