//! tool_dispatch：注册表按 name 分发 / 未知工具报错 / 规格齐全

use serde_json::json;

use crate::agent::tools::{ToolContext, ToolRegistry};

#[tokio::test]
async fn registry_has_v1_tools() {
    let reg = ToolRegistry::v1();
    let specs = reg.specs();
    assert_eq!(
        specs.len(),
        10,
        "v1 应注册十个工具（三通用 + 基线体系四件 + 产物登记 + 基线闭合 + 问卷代答）"
    );
    assert!(reg.get("parse_document").is_some());
    assert!(reg.get("workspace_files").is_some());
    assert!(reg.get("ask_user").is_some());
    assert!(reg.get("baseline_create").is_some());
    assert!(reg.get("baseline_query").is_some());
    assert!(reg.get("requirement_query").is_some());
    assert!(reg.get("requirement_write").is_some());
    assert!(reg.get("artifact_registry").is_some());
    assert!(reg.get("baseline_seal").is_some());
    assert!(reg.get("questionnaire_answer").is_some());
    assert!(reg.get("no_such_tool").is_none(), "未知工具不应注册");
    for spec in specs {
        assert!(!spec.description.is_empty(), "{:?} 描述不应为空", spec.name);
        assert_eq!(spec.input_schema["type"], "object");
    }
}

#[tokio::test]
async fn dispatch_write_read_list_via_workspace_files() {
    let root = std::env::temp_dir().join(format!("fde-tool-ws-{}", std::process::id()));
    let reg = ToolRegistry::v1();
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

    // write
    let res = reg
        .get("workspace_files")
        .expect("工具应存在")
        .call(
            json!({"action": "write", "path": "docs/产物.md", "content": "# 需求稿"}),
            &ctx,
        )
        .await;
    assert!(!res.is_error, "write 应成功: {}", res.content);

    // read
    let res = reg
        .get("workspace_files")
        .expect("工具应存在")
        .call(json!({"action": "read", "path": "docs/产物.md"}), &ctx)
        .await;
    assert!(
        res.content.contains("需求稿"),
        "read 应取回内容: {}",
        res.content
    );

    // list
    let res = reg
        .get("workspace_files")
        .expect("工具应存在")
        .call(json!({"action": "list"}), &ctx)
        .await;
    assert!(
        res.content.contains("docs/产物.md"),
        "list 应含产物: {}",
        res.content
    );

    // 参数缺失 → 错误结果（不 panic）
    let res = reg
        .get("workspace_files")
        .expect("工具应存在")
        .call(json!({"action": "read"}), &ctx)
        .await;
    assert!(res.is_error, "缺 path 应返回错误结果");

    // 越界路径 → 错误结果
    let res = reg
        .get("workspace_files")
        .expect("工具应存在")
        .call(json!({"action": "read", "path": "../secret"}), &ctx)
        .await;
    assert!(res.is_error, "穿越路径应返回错误结果");

    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn parse_document_tool_dispatches_parser() {
    let root = std::env::temp_dir().join(format!("fde-tool-parse-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("建目录");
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
    std::fs::write(root.join("uploads.csv"), "名称,价格\n订单,99\n").expect("写 csv");

    let reg = ToolRegistry::v1();
    let res = reg
        .get("parse_document")
        .expect("工具应存在")
        .call(json!({"rel_path": "uploads.csv"}), &ctx)
        .await;
    assert!(!res.is_error, "解析应成功: {}", res.content);
    assert!(
        res.content.contains("订单"),
        "解析文本应入结果: {}",
        res.content
    );

    // 缺参数
    let res = reg
        .get("parse_document")
        .expect("工具应存在")
        .call(json!({}), &ctx)
        .await;
    assert!(res.is_error);

    std::fs::remove_dir_all(&root).ok();
}
