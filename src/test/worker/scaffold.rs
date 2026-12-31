//! worker/scaffold：install_scaffold 落位 + ensure_node_modules 预飞
//!
//! 覆盖目标: src::worker::scaffold::install_scaffold / ensure_node_modules
//! 不依赖 DB，全部走 tempdir fixture。

use std::path::{Path, PathBuf};

use crate::shared::config::PrototypeSection;
use crate::shared::workspace_fs::WorkspaceFs;
use crate::worker::scaffold::{ensure_node_modules, install_scaffold};

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fde-scaffold-test-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("创建临时根目录");
    dir
}

/// 造 mini 脚手架 fixture：
/// package.json + src/pages/index/index.html + src/main.tsx
/// node_modules/stale.js（排除项）/ dist/（排除项）/ .git/HEAD（排除项）
fn make_scaffold_fixture(root: &Path) {
    let write = |rel: &str, body: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().expect("有父目录")).expect("建 fixture 目录");
        std::fs::write(&p, body).expect("写 fixture 文件");
    };
    write("package.json", r#"{"name":"proto-scaffold"}"#);
    write("src/pages/index/index.html", "<html>index</html>");
    write("src/main.tsx", "console.log('boot')");
    write("node_modules/stale.js", "should-not-copy");
    write("dist/old.html", "should-not-copy");
    write(".git/HEAD", "should-not-copy");
}

/// 清空产物目录内全部文件（防跨用例 tempdir 残留）
fn cleanup(root: &Path) {
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test]
async fn install_scaffold_copies_files_and_skips_excluded_dirs() {
    let fixture = temp_root("fixture");
    let ws_root = temp_root("ws-copy");
    make_scaffold_fixture(&fixture);

    let ws = WorkspaceFs::open(&ws_root, 1);
    ws.prepare().await.expect("prepare 应成功");

    let count = install_scaffold(&ws, &fixture).await.expect("落位应成功");
    assert_eq!(count, 3, "应拷贝 3 个文件（排除 node_modules/dist/.git）");

    // 内容与 fixture 一致
    let page = ws.read("prototype_work/src/pages/index/index.html").await.unwrap();
    assert_eq!(page, b"<html>index</html>");
    assert!(ws.exists("prototype_work/package.json").await.unwrap());

    // 排除项不出现
    for excluded in ["node_modules/stale.js", "dist/old.html", ".git/HEAD"] {
        assert!(
            !ws.exists(&format!("prototype_work/{excluded}")).await.unwrap(),
            "排除项不应落位: {excluded}"
        );
    }

    cleanup(&fixture);
    cleanup(&ws_root);
}

#[tokio::test]
async fn install_scaffold_is_idempotent_and_clears_stale_files() {
    let fixture = temp_root("fixture-idem");
    let ws_root = temp_root("ws-idem");
    make_scaffold_fixture(&fixture);

    let ws = WorkspaceFs::open(&ws_root, 2);
    ws.prepare().await.expect("prepare 应成功");

    // 第一轮落位后，模型/旧版本残留一个脚手架没有的文件
    install_scaffold(&ws, &fixture).await.expect("首次落位应成功");
    ws.write("prototype_work/src/pages/index/stale_page.tsx", b"old leftover")
        .await
        .expect("写残留文件");

    // 第二轮落位：残留文件必须消失（防旧文件残留给模型当参照）
    install_scaffold(&ws, &fixture).await.expect("二次落位应成功");
    assert!(
        !ws.exists("prototype_work/src/pages/index/stale_page.tsx").await.unwrap(),
        "旧残留文件应被先清后写清除"
    );
    assert!(
        ws.exists("prototype_work/src/pages/index/index.html").await.unwrap(),
        "脚手架文件应正常重新落位"
    );

    cleanup(&fixture);
    cleanup(&ws_root);
}

#[tokio::test]
async fn install_scaffold_rejects_missing_root() {
    let ws_root = temp_root("ws-missing");
    let ws = WorkspaceFs::open(&ws_root, 3);
    ws.prepare().await.expect("prepare 应成功");

    let result = install_scaffold(&ws, &ws_root.join("no-such-scaffold")).await;
    assert!(result.is_err(), "脚手架根不存在应报错");

    cleanup(&ws_root);
}

#[tokio::test]
async fn ensure_node_modules_skips_when_present() {
    let work = temp_root("work-present");
    // npm_path 指向不存在的可执行：若真发起子进程会直接失败，通过即证明跳过了
    let cfg = PrototypeSection {
        npm_path: "/no-such-npm-binary".to_string(),
        ..PrototypeSection::with_defaults()
    };
    std::fs::create_dir_all(work.join("node_modules")).expect("预置 node_modules");

    ensure_node_modules(&work, &cfg)
        .await
        .expect("node_modules 在场应跳过安装");

    cleanup(&work);
}

#[tokio::test]
async fn ensure_node_modules_runs_fake_npm_ci_when_missing() {
    let work = temp_root("work-missing");
    // 假 npm：创建 node_modules 留痕并退出 0（构建链路可测性的根，步骤 07 约定）
    let fake_npm = temp_root("fake-npm").join("npm");
    std::fs::write(
        &fake_npm,
        "#!/bin/sh\nmkdir -p node_modules\necho 'fake ci ran' > npm-ci.log\n",
    )
    .expect("写假 npm 脚本");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fake_npm, std::fs::Permissions::from_mode(0o755))
        .expect("赋可执行权限");

    let cfg = PrototypeSection {
        npm_path: fake_npm.display().to_string(),
        ..PrototypeSection::with_defaults()
    };

    ensure_node_modules(&work, &cfg)
        .await
        .expect("假 npm ci 应执行成功");

    // 假 npm 确实被调用（cwd 钉死项目目录）
    let log = std::fs::read_to_string(work.join("npm-ci.log")).expect("假 npm 应在工作目录留痕");
    assert_eq!(log.trim(), "fake ci ran");

    cleanup(&work);
    cleanup(fake_npm.parent().expect("有父目录"));
}
