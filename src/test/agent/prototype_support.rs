//! agent/prototype_support：npm_exec / run_build 受控执行体（假 npm 注入，无 node 环境依赖）

use std::path::Path;

use crate::agent::prototype_support::{PrototypeBuildCfg, npm_exec, run_build};
use crate::test::common::{cleanup_dir, make_fake_npm, npm_cfg};

fn cfg(npm_path: &str, timeout_secs: u64) -> PrototypeBuildCfg {
    npm_cfg(npm_path, timeout_secs)
}

fn cleanup(root: &Path) {
    cleanup_dir(root);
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

#[tokio::test]
async fn run_build_succeeds_with_output_tail() {
    let (script, root) = make_fake_npm("build-ok", "#!/bin/sh\necho vite-built\n");
    let out = run_build(root.as_path(), &cfg(&script.display().to_string(), 30))
        .await
        .expect("构建成功应 Ok");
    assert!(out.contains("vite-built"), "应含构建输出: {out}");
    cleanup(&root);
}

#[tokio::test]
async fn run_build_fails_with_error_tail_on_compile_error() {
    let (script, root) = make_fake_npm("build-fail", "#!/bin/sh\necho 'TS2304: x not found' >&2\nexit 2\n");
    let err = run_build(root.as_path(), &cfg(&script.display().to_string(), 30))
        .await
        .expect_err("编译报错应 Err");
    let err = err.to_string();
    assert!(err.contains("TS2304"), "应含报错尾部供模型修复: {err}");
    cleanup(&root);
}
