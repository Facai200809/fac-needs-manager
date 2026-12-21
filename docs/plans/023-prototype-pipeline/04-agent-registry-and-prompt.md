# 步骤 04：prototype registry 与提示词装配

> 文件：`src/agent/tools/mod.rs` · `src/agent/prototype_prompt.rs`（新）
> 依赖：步骤 02（JobKind）

---

## 目标

ToolRegistry::prototype() 装配（workspace_files 单工具、无 HITL）+ 输入装配模块（PRD 全文 + 索引）+ 三步方法论系统提示词生成。

---

## 模块结构

```
src/agent/
├── tools/mod.rs             [改] prototype() 装配函数
└── prototype_prompt.rs      [新] PrototypeInputs 采集 + build_prototype_system_prompt
```

---

## 核心定义

```rust
// tools/mod.rs —— 与 v1()/interview() 同构
impl ToolRegistry {
    /// prototype 模式（ADR-021）：workspace_files 单工具；无 ask_user（无 HITL 一次性
    /// 跑完）、无 db 类工具（输入已装配进提示词，登记由 worker 收口）
    pub fn prototype() -> Self {
        Self::from_list(vec![Arc::new(workspace_files::WorkspaceFiles)])
    }
}

// prototype_prompt.rs
/// 输入采集产物（runner 传入 build_session / 系统提示词）
pub struct PrototypeInputs {
    pub prd_markdown: String,           // PRD 产物文件全文（已读盘）
    pub artifact_index: Vec<ArtifactIndexEntry>,  // 其余四产物索引
    pub requirement_index: Vec<RequirementIndexEntry>, // baselined 条目索引
}

pub struct ArtifactIndexEntry {
    pub artifact_type_label: &'static str, // 中文类型名
    pub file_name: String,
    pub relative_path: String,             // workspace 内相对路径，模型 read 用
}

pub struct RequirementIndexEntry {
    pub id: i64,
    pub title: String,
    pub story: String, // 用户故事一句话
}

/// 采集：db 查该 sealed 基线五产物登记行 + baselined 未删条目；WorkspaceFs 读 PRD 全文。
/// PRD 文件缺失 → Err（sealed 基线五类齐全是 seal 守卫保证的，缺失属数据异常，fail-fast）
pub async fn collect_inputs(
    db: &DatabaseConnection,
    ws: &WorkspaceFs,
    baseline_id: i64,
) -> anyhow::Result<PrototypeInputs> { /* 占位 */ }

/// 系统提示词：三步方法论 + 输出契约 + PRD 全文 + 两段索引 + 模板种子说明（步骤 05 注入）
pub fn build_prototype_system_prompt(inputs: &PrototypeInputs, seeds_dir: &str) -> String { /* 占位 */ }
```

---

## 调用关系

```
worker runner（步骤 06）
    └─ collect_inputs(db, ws, baseline_id) ─→ PrototypeInputs
    └─ build_prototype_system_prompt(&inputs, seeds) ─→ system prompt
    └─ ToolRegistry::prototype() + LoopEngine ─→ 一次性 run（无挂起）
```

---

## 设计要点

1. PRD 全文在场、其余索引化：PRD 是原型第一输入必须全文在场；条目/产物篇幅无上界，索引 + read 把上下文钉死（ADR-021 用户决议）
2. 索引带 relative_path：模型按路径 workspace_files read，gateway 无需中转——工作空间对模型就是文件系统
3. prototype() 不含 ask_user 是结构性保证而非提示词约定：registry 没挂就调不到，HITL 路径物理不存在
4. 方法论提示词三段式（步骤 05 模板种子配合）：① 先蓝图后页面（blueprint.md 落盘）② 覆盖矩阵全勾、缺口显式声明 ③ 低保真可点击即止；提示词同时声明输出契约（落笔目录 prototype_work/、入口唯一 index.html、assets 相对引用、禁视觉高保真）
5. 纯函数 build_prototype_system_prompt 不做 IO——采集与拼装分离，单测零依赖
