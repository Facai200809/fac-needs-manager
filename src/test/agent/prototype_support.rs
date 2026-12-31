//! agent/prototype_support：npm_exec 受控执行体（假 npm 注入，无 node 环境依赖）

use std::path::{Path, PathBuf};

use crate::agent::prototype_support::{PrototypeBuildCfg, npm_exec};

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fde-npm-exec-test-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("创建临时根目录");
    dir
}

/// 写假 npm 脚本并赋可执行权限，返回（脚本路径，脚本所在目录）
fn make_fake_npm(tag: &str, body: &str) -> (PathBuf, PathBuf) {
    let root = temp_root(tag);
    let script = root.join("npm");
    std::fs::write(&script, body).expect("写假 npm 脚本");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("赋可执行权限");
    (script, root)
}

fn cfg(npm_path: &str, timeout_secs: u64) -> PrototypeBuildCfg {
    PrototypeBuildCfg {
        npm_path: npm_path.to_string(),
        build_timeout_secs: timeout_secs,
    }
}

fn cleanup(root: &Path) {
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test]
async fn npm_exec_returns_combined_output_on_success() {
    let (script, root) = make_fake_npm("ok", "#!/bin/sh\necho stdout-line\necho stderr-line >&2\n");
    let out = npm_exec(root.as_path(), &["ci"], &cfg(&script.display().to_string(), 30))
        .await
        .expect("成功应返回 Ok");
    assert!(out.contains("stdout-line"), "应含 stdout: {out}");
    assert!(out.contains("stderr-line"), "应合并 stderr: {out}");
    cleanup(&root);
}

#[tokio::test]
async fn npm_exec_fails_with_exit_code_and_tail_on_nonzero() {
    let (script, root) = make_fake_npm("fail", "#!/bin/sh\necho 'err tail' >&2\nexit 1\n");
    let err = npm_exec(root.as_path(), &["run", "build"], &cfg(&script.display().to_string(), 30))
        .await
        .expect_err("非零退出应 Err");
    let err = err.to_string();
    assert!(err.contains("退出码 Some(1)"), "应含退出码: {err}");
    assert!(err.contains("err tail"), "应含报错尾部: {err}");
    cleanup(&root);
}

#[tokio::test]
async fn npm_exec_truncates_output_tail_to_limit() {
    // 7000 行 × ~10 字符 ≫ 6000 字符上限，验证尾部截断生效
    let (script, root) = make_fake_npm(
        "tail",
        "#!/bin/sh\ni=0\nwhile [ $i -lt 7000 ]; do echo \"line-$i-xxxxxxxx\"; i=$((i+1)); done\n",
    );
    let out = npm_exec(root.as_path(), &["ci"], &cfg(&script.display().to_string(), 30))
        .await
        .expect("成功应返回 Ok");
    let char_count = out.chars().count();
    assert!(char_count <= 6000, "输出应截断至 ≤6000 字符，实际 {char_count}");
    assert!(out.contains("line-6999"), "应保留尾部内容: …{}", &out[out.len() - 60..]);
    cleanup(&root);
}

#[tokio::test]
async fn npm_exec_times_out_and_bails() {
    let (script, root) = make_fake_npm("slow", "#!/bin/sh\nsleep 5\n");
    let err = npm_exec(root.as_path(), &["ci"], &cfg(&script.display().to_string(), 1))
        .await
        .expect_err("超时应 Err");
    let err = err.to_string();
    assert!(err.contains("超时（1s）"), "应报超时: {err}");
    cleanup(&root);
}
