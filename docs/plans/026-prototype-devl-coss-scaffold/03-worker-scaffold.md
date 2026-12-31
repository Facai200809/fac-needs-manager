# 步骤 03：worker/scaffold.rs——脚手架落位

> 文件：`src/worker/scaffold.rs`（新增）、`src/worker/mod.rs`（登记模块）
> 依赖：[步骤 01](./01-scaffold-project.md)（脚手架存在）、[步骤 02](./02-config-and-rules.md)（scaffold_root 配置）

---

## 目标

worker 侧把仓库脚手架模板拷入项目 workspace（经 WorkspaceFs，项目隔离不破），并在构建前置好 node_modules。

---

## 模块结构

```
src/worker/
├── mod.rs          ← pub mod scaffold;
└── scaffold.rs     ← install_scaffold / ensure_node_modules
```

---

## 核心定义

```rust
//! 脚手架落位（ADR-024）：scaffold_root → workspace/{pid}/prototype_work/
//! scaffold_root 读取是 domain-extra-rule §2 登记豁免点（系统资产装配）；
//! 写入一律经 WorkspaceFs（项目隔离红线不破）。

/// 脚手架落位（幂等：先清空 prototype_work/ 再全量拷贝，防旧文件残留）
/// 跳过 node_modules/、dist/、.git/；返回拷贝文件数（日志用）
pub async fn install_scaffold(
    ws: &WorkspaceFs,
    scaffold_root: &Path,       // AppConfig.prototype.scaffold_root 解析后的绝对路径
) -> anyhow::Result<usize> {
    // 伪代码：递归读 scaffold_root（std::fs，豁免点）
    //   for file in walk(scaffold_root) 跳过排除目录:
    //     rel = file.strip_prefix(scaffold_root)?
    //     ws.write(&format!("{PROTOTYPE_WORK_DIR}/{rel}"), bytes).await?
    // prototype_work/ 目录已存在时先清空（复用 register_prototype 的先清后写惯例）
}

/// node_modules 预飞：缺失时 npm ci（cwd = 项目 workspace 的 prototype_work 绝对路径）
/// npm 命令经 agent::prototype_support::npm_exec 受控执行体（worker→agent 合法依赖）
pub async fn ensure_node_modules(
    abs_work_dir: &Path,
    cfg: &PrototypeSection,
) -> anyhow::Result<()> {
    // if abs_work_dir.join("node_modules").exists() → Ok(())
    // else agent::prototype_support::npm_exec(abs_work_dir, &["ci"], cfg.build_timeout_secs).await
}
```

---

## 调用关系

```
runner（步骤 06）
  └─▶ install_scaffold(&ws, scaffold_root)        # WorkspaceFs 写 prototype_work/
  └─▶ ensure_node_modules(abs_work_dir, cfg)      # 缺失才 npm ci（重复生成免 install）
          └─▶ agent::prototype_support::npm_exec  # 步骤 04 定义，tokio::process 受控执行
```

---

## 设计要点

1. **先清后写**：与 register_prototype 覆盖语义同惯例——脚手架版本升级后，workspace 内旧文件不得残留给模型当参照
2. **node_modules 预飞而非每次构建装**：npm ci 一次 ~分钟级，重复生成（覆盖语义高频）直接复用 workspace 内已装的 node_modules；缺失才装，超时走 build_timeout_secs
3. **拷贝走 WorkspaceFs**：源读取是登记豁免的系统资产装配，但落位目标必须过 WorkspaceFs——项目隔离红线只松"读"不松"写"
4. **排除项钉死**：node_modules（不可拷贝——体量与符号链接）/ dist（旧产物）/ .git；拷贝清单写日志便于排查脚手架版本
