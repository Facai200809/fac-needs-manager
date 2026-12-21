# 步骤 03：WorkspaceFs 与解析器白名单

> 文件：`src/shared/workspace_fs.rs`、`src/shared/parser/`
> 依赖：[步骤 01](./01-crate-scaffold.md)（可与步骤 02 并行）

---

## 目标

受限文件读写助手与固定解析器白名单就位——全 crate 唯一 fs 入口与唯一文件解析入口。

---

## 模块结构

```
src/shared/workspace_fs.rs      受限读写助手（前缀校验 + 防目录穿越）
src/shared/parser/
├── mod.rs                       DocumentParser trait + 注册表
├── xlsx.rs / csv.rs / docx.rs   表格与文档解析（calamine / csv / docx-rs）
├── pdf.rs                       pdf 文本抽取（pdf-extract）
├── ocr.rs / transcribe.rs       OCR / 音频转写（v1 先留 trait 与 stub，接 API 属后续）
└── fixtures/                    解析测试样例文件
```

---

## 核心定义

```rust
// workspace_fs.rs（ADR-005：全 crate 唯一 fs 入口，domain-extra-rule §2）
pub struct WorkspaceFs { project_root: PathBuf }

impl WorkspaceFs {
    /// 绑定项目工作空间：{workspace_root}/project-{id}/
    pub fn open(workspace_root: &Path, project_id: i64) -> Self { /* ... */ }

    /// 相对路径解析：归一化后必须仍在 project_root 内，越界即错（防 ../ 穿越）
    pub fn resolve(&self, rel: &str) -> anyhow::Result<PathBuf> { /* ... */ }

    pub async fn write(&self, rel: &str, bytes: &[u8]) -> anyhow::Result<PathBuf> { /* ... */ }
    pub async fn read(&self, rel: &str) -> anyhow::Result<Vec<u8>> { /* ... */ }
    pub async fn list(&self) -> anyhow::Result<Vec<FileEntry>> { /* ... */ }
}

// parser/mod.rs（ADR-006：固定白名单，无任意代码执行）
pub struct ParsedDoc { pub text: String, pub meta: Json }

#[async_trait]
pub trait DocumentParser: Send + Sync {
    fn supports(&self, suffix: &str) -> bool;
    async fn parse(&self, ws: &WorkspaceFs, rel_path: &str) -> anyhow::Result<ParsedDoc>;
}

/// 按后缀挑选解析器；无匹配解析器 → 明确报错（不 fallback 执行任何脚本）
pub fn parse_file(ws: &WorkspaceFs, rel_path: &str) -> anyhow::Result<ParsedDoc> { /* ... */ }
```

---

## 调用关系

```
gateway(附件上传) ─┐
agent/tools       ─┼─► WorkspaceFs（唯一 fs 入口）
worker            ─┘         │
                             └─► parser::parse_file（唯一解析入口）
```

---

## 设计要点

1. **单点校验**：`resolve` 是唯一路径出口，目录穿越在此一次拦住，静态检测（agent/gateway 禁 fs 直写）保护入口不被绕过
2. **无匹配解析器即报错**：不提供脚本 fallback，守住"无任意代码执行"边界（ADR-006）
3. **OCR/转写先留 trait 与 stub**：接口先冻结，外部 API 接入不改变调用方

---

## 测试清单（src/test/shared/）

- `workspace_fs.rs`：正常读写 / `../` 穿越拦截 / 绝对路径拦截 / list 结构
- `parsers.rs`：xlsx/csv/docx/pdf 样例文件解析文本正确 / 无匹配后缀报错
