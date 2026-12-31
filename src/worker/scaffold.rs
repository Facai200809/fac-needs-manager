//! 脚手架落位（ADR-024）：scaffold_root → workspace/{pid}/prototype_work/
//!
//! scaffold_root 读取是 domain-extra-rule §2 登记豁免点（系统资产装配，脚手架体积
//! 数 MB 不宜 include_bytes 嵌入）；写入一律经 WorkspaceFs——项目隔离红线只松"读"不松"写"。

use std::collections::HashSet;
use std::path::Path;

use crate::agent::prototype_prompt::PROTOTYPE_WORK_DIR;
use crate::agent::prototype_support::{PrototypeBuildCfg, npm_exec};
use crate::shared::config::PrototypeSection;
use crate::shared::workspace_fs::WorkspaceFs;

/// 排除目录：node_modules（体量与符号链接）/ dist（旧产物）/ .git
const EXCLUDED_DIRS: [&str; 3] = ["node_modules", "dist", ".git"];

/// 脚手架落位（幂等：先清空 prototype_work/ 再全量拷贝，防旧文件残留给模型当参照；
/// node_modules/ 例外保留供依赖预飞跨 run 复用）
/// 跳过排除目录与符号链接；返回拷贝文件数（日志用）
pub async fn install_scaffold(ws: &WorkspaceFs, scaffold_root: &Path) -> anyhow::Result<usize> {
    if !scaffold_root.is_dir() {
        anyhow::bail!("脚手架根目录不存在: {}", scaffold_root.display());
    }

    // 先清后写（复用 register_prototype 覆盖语义同惯例）：清空 workspace 内旧
    // prototype_work 文件，但保留 node_modules/——已装依赖跨 run 复用（ensure_node_modules
    // 缺失才 npm ci），清掉会让预飞每次全量重装，预飞失去意义
    let keep_prefix = format!("{PROTOTYPE_WORK_DIR}/node_modules/");
    for entry in ws.list().await? {
        if entry.path.starts_with(&format!("{PROTOTYPE_WORK_DIR}/"))
            && !entry.path.starts_with(&keep_prefix)
            && !entry.is_dir
        {
            ws.delete(&entry.path).await?;
        }
    }

    let excluded: HashSet<&str> = EXCLUDED_DIRS.into();
    let mut count = 0usize;
    walk_and_copy(ws, scaffold_root, scaffold_root, &excluded, &mut count).await?;
    tracing::info!(
        scaffold_root = %scaffold_root.display(),
        files = count,
        "脚手架落位完成"
    );
    Ok(count)
}

/// 递归拷贝：源读取走 std::fs（§2 豁免点），落位一律经 ws.write
async fn walk_and_copy(
    ws: &WorkspaceFs,
    root: &Path,
    dir: &Path,
    excluded: &HashSet<&str>,
    count: &mut usize,
) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let Some(rel) = path.strip_prefix(root).ok().map(|p| p.to_path_buf()) else {
            continue;
        };
        let name = rel
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if excluded.contains(name.as_str()) {
                tracing::debug!(dir = %rel.display(), "跳过排除目录");
                continue;
            }
            // Box::pin 打断递归 future 的无限尺寸（async fn 递归必需的间接层）
            Box::pin(walk_and_copy(ws, root, &path, excluded, count)).await?;
        } else if file_type.is_file() {
            // 符号链接等非常规条目不拷贝（node_modules 可能残留 symlink，防逃逸）
            let bytes = std::fs::read(&path)?;
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            ws.write(&format!("{PROTOTYPE_WORK_DIR}/{rel_str}"), &bytes).await?;
            tracing::debug!(file = %rel_str, "脚手架文件落位");
            *count += 1;
        }
    }
    Ok(())
}

/// node_modules 预飞：缺失时 npm ci（cwd = 项目 workspace 的 prototype_work 绝对路径）
/// npm 命令经 agent::prototype_support::npm_exec 受控执行体（worker→agent 合法依赖）
pub async fn ensure_node_modules(
    abs_work_dir: &Path,
    cfg: &PrototypeSection,
) -> anyhow::Result<()> {
    if abs_work_dir.join("node_modules").exists() {
        tracing::debug!(dir = %abs_work_dir.display(), "node_modules 已在场，跳过安装");
        return Ok(());
    }
    // 重复生成（覆盖语义高频）直接复用已装依赖，仅首次落位装一次；超时走 build_timeout_secs
    let build_cfg = PrototypeBuildCfg {
        npm_path: cfg.npm_path.clone(),
        build_timeout_secs: cfg.build_timeout_secs,
    };
    tracing::info!(dir = %abs_work_dir.display(), "node_modules 缺失，执行 npm ci");
    let output = npm_exec(abs_work_dir, &["ci"], &build_cfg).await?;
    tracing::debug!(output = %output, "npm ci 完成");
    Ok(())
}
