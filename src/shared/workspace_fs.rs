//! WorkspaceFs：全 crate 唯一 fs 入口（ADR-005，domain-extra-rule §2）
//!
//! agent / gateway / worker 的文件读写一律经本助手；`resolve` 单点做路径归一化
//! 与目录穿越拦截，静态检测（agent/gateway 禁 `(std::fs|tokio::fs)::`）保护入口不被绕过。

use std::path::{Component, Path, PathBuf};

use serde::Serialize;

/// 文件条目（list 输出）
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    /// 相对项目根的路径
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
}

/// 受限文件读写助手（绑定单个项目工作空间）
#[derive(Clone, Debug)]
pub struct WorkspaceFs {
    project_root: PathBuf,
}

impl WorkspaceFs {
    /// 绑定项目工作空间：{workspace_root}/project-{id}/
    pub fn open(workspace_root: &Path, project_id: i64) -> Self {
        Self {
            project_root: workspace_root.join(format!("project-{project_id}")),
        }
    }

    /// 从已派生的项目根直接绑定（工具上下文 / 测试用）
    pub fn from_project_root(project_root: PathBuf) -> Self {
        Self { project_root }
    }

    /// 项目根路径
    pub fn project_root(&self) -> &Path {
        &self.project_root
    }

    /// 相对路径解析：归一化后必须仍在 project_root 内，越界即错（防 `../` 穿越与绝对路径）
    pub fn resolve(&self, rel: &str) -> anyhow::Result<PathBuf> {
        if rel.is_empty() {
            anyhow::bail!("路径不能为空");
        }
        let rel_path = Path::new(rel);
        if rel_path.is_absolute() {
            anyhow::bail!("禁止绝对路径: {rel}");
        }
        let mut normalized = PathBuf::new();
        for comp in rel_path.components() {
            match comp {
                Component::Normal(p) => normalized.push(p),
                Component::CurDir => {}
                other => anyhow::bail!("路径含非法组件 {other:?}: {rel}"),
            }
        }
        if normalized.as_os_str().is_empty() {
            anyhow::bail!("路径归一化后为空: {rel}");
        }
        let resolved = self.project_root.join(normalized);
        // 双保险：解析结果必须仍在项目根内
        if !resolved.starts_with(&self.project_root) {
            anyhow::bail!("路径越界（目录穿越拦截）: {rel}");
        }
        Ok(resolved)
    }

    /// 预创建项目根目录（项目创建 / run 启动前调用）
    pub async fn prepare(&self) -> anyhow::Result<()> {
        tokio::fs::create_dir_all(&self.project_root)
            .await
            .map_err(|e| {
                anyhow::anyhow!("创建工作空间失败 {}/: {e}", self.project_root.display())
            })?;
        Ok(())
    }

    /// 写文件（自动创建父目录），返回绝对路径
    pub async fn write(&self, rel: &str, bytes: &[u8]) -> anyhow::Result<PathBuf> {
        let path = self.resolve(rel)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| anyhow::anyhow!("创建目录失败 {}: {e}", parent.display()))?;
        }
        tokio::fs::write(&path, bytes)
            .await
            .map_err(|e| anyhow::anyhow!("写文件失败 {}: {e}", path.display()))?;
        Ok(path)
    }

    /// 读文件
    pub async fn read(&self, rel: &str) -> anyhow::Result<Vec<u8>> {
        let path = self.resolve(rel)?;
        tokio::fs::read(&path)
            .await
            .map_err(|e| anyhow::anyhow!("读文件失败 {}: {e}", path.display()))
    }

    /// 文件是否存在（登记搬运前置 stat 用）
    pub async fn exists(&self, rel: &str) -> anyhow::Result<bool> {
        let path = self.resolve(rel)?;
        tokio::fs::try_exists(&path)
            .await
            .map_err(|e| anyhow::anyhow!("探测文件失败 {}: {e}", path.display()))
    }

    /// 删除文件（不存在视为已删除，幂等）
    pub async fn delete(&self, rel: &str) -> anyhow::Result<()> {
        let path = self.resolve(rel)?;
        match tokio::fs::remove_file(&path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(anyhow::anyhow!("删除文件失败 {}: {e}", path.display())),
        }
    }

    /// 递归列出项目空间内全部文件
    pub async fn list(&self) -> anyhow::Result<Vec<FileEntry>> {
        if !self.project_root.exists() {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        let mut stack = vec![self.project_root.clone()];
        while let Some(dir) = stack.pop() {
            let mut rd = tokio::fs::read_dir(&dir)
                .await
                .map_err(|e| anyhow::anyhow!("读取目录失败 {}: {e}", dir.display()))?;
            while let Some(entry) = rd
                .next_entry()
                .await
                .map_err(|e| anyhow::anyhow!("遍历目录失败 {}: {e}", dir.display()))?
            {
                let abs = entry.path();
                let meta = entry
                    .metadata()
                    .await
                    .map_err(|e| anyhow::anyhow!("读取元数据失败 {}: {e}", abs.display()))?;
                let rel = abs
                    .strip_prefix(&self.project_root)
                    .unwrap_or(abs.as_path())
                    .to_string_lossy()
                    .to_string();
                if meta.is_dir() {
                    stack.push(abs.clone());
                }
                entries.push(FileEntry {
                    path: rel,
                    size: meta.len(),
                    is_dir: meta.is_dir(),
                });
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(entries)
    }
}
