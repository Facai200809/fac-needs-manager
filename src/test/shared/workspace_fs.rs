//! workspace_fs：正常读写 / 穿越拦截 / 绝对路径拦截 / list 结构

use std::path::PathBuf;

use crate::shared::workspace_fs::WorkspaceFs;

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fde-ws-test-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("创建临时根目录");
    dir
}

#[tokio::test]
async fn write_read_list_roundtrip() {
    let root = temp_root("rw");
    let ws = WorkspaceFs::open(&root, 42);
    ws.prepare().await.expect("prepare 应成功");

    ws.write("docs/a/b.txt", b"hello fde")
        .await
        .expect("写入应成功");
    let bytes = ws.read("docs/a/b.txt").await.expect("读取应成功");
    assert_eq!(bytes, b"hello fde");

    let entries = ws.list().await.expect("list 应成功");
    assert!(
        entries
            .iter()
            .any(|e| e.path == "docs/a/b.txt" && !e.is_dir && e.size == 9),
        "list 应含写入文件: {:?}",
        entries
    );

    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn traversal_and_absolute_rejected() {
    let root = temp_root("sec");
    let ws = WorkspaceFs::open(&root, 7);
    ws.prepare().await.expect("prepare 应成功");

    assert!(ws.resolve("../escape.txt").is_err(), "../ 穿越应被拦截");
    assert!(
        ws.resolve("a/../../escape.txt").is_err(),
        "多层 ../ 穿越应被拦截"
    );
    assert!(ws.resolve("/etc/passwd").is_err(), "绝对路径应被拦截");
    assert!(ws.resolve("").is_err(), "空路径应被拦截");
    // 写入与读取同样被拦截
    assert!(ws.write("../evil.txt", b"x").await.is_err());
    assert!(ws.read("../Cargo.toml").await.is_err());

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn project_root_layout() {
    let root = temp_root("layout");
    let ws = WorkspaceFs::open(&root, 123);
    assert!(
        ws.project_root().ends_with("project-123"),
        "项目根应为 project-{{id}} 布局: {:?}",
        ws.project_root()
    );
    std::fs::remove_dir_all(&root).ok();
}
