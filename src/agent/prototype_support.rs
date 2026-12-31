//! prototype_support：npm 子进程受控执行体（ADR-024 决策 4）
//!
//! 命令固定、cwd 钉死、模型零传参——无注入面；domain-extra-rule §2 登记豁免的
//! 唯一 agent 侧发起口。npm/vite 构建子进程在项目 workspace 内写文件
//! （node_modules/dist），属固定命令副作用，不经 WorkspaceFs。

use std::path::Path;

/// 输出尾部截断上限（字符）：TS 首轮报错动辄上百条，防止上下文爆炸
const OUTPUT_TAIL_CHARS: usize = 6000;

/// 构建配置（runner 从 AppConfig.prototype 提炼注入；单测可注入假 npm 脚本）
#[derive(Clone, Debug)]
pub struct PrototypeBuildCfg {
    /// npm 可执行文件路径（2-Cards 的 node 可能走 nvm 非标准 PATH，不假设环境）
    pub npm_path: String,
    /// 单次构建超时（秒），超时杀进程判失败
    pub build_timeout_secs: u64,
}

/// 受控 npm 执行：cwd 钉死、超时杀进程（kill_on_drop + 回收）、返回 stdout+stderr 合并尾部
pub async fn npm_exec(cwd: &Path, args: &[&str], cfg: &PrototypeBuildCfg) -> anyhow::Result<String> {
    let display = format!("npm {} @ {}", args.join(" "), cwd.display());
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(cfg.build_timeout_secs),
        tokio::process::Command::new(&cfg.npm_path)
            .args(args)
            .current_dir(cwd)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| anyhow::anyhow!("{} 超时（{}s）", display, cfg.build_timeout_secs))?
    .map_err(|e| anyhow::anyhow!("{display} 启动失败: {e}"))?;

    // 合并双流：vite/tsc 报错多走 stderr，npm 摘要走 stdout
    let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    if !output.status.success() {
        anyhow::bail!("{} 退出码 {:?}\n{}", display, output.status.code(), tail(&combined));
    }
    Ok(tail(&combined))
}

/// 跑构建：成功返回输出尾部（模型留痕），失败返回 Err（报错尾部 ≤6000 字符防上下文爆炸）。
/// agent 工具与 runner 收口（步骤 06）共用同一执行体，保证 dist 来源一致
pub async fn run_build(cwd: &Path, cfg: &PrototypeBuildCfg) -> anyhow::Result<String> {
    npm_exec(cwd, &["run", "build"], cfg).await
}

/// 取尾部 ≤6000 字符（按字符边界截断，防 UTF-8 切半）
fn tail(s: &str) -> String {
    let char_count = s.chars().count();
    if char_count <= OUTPUT_TAIL_CHARS {
        return s.to_string();
    }
    s.chars().skip(char_count - OUTPUT_TAIL_CHARS).collect()
}
