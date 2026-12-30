# 步骤 02：prototype_prompt 嵌入表与落盘改造

> 文件：`src/agent/prototype_prompt.rs`
> 依赖：[步骤 01](./01-vendor-assets-and-drop-old-seeds.md)

---

## 目标

种子嵌入从"design.css + 四骨架"改为"Tabler 资产四件 + 六页骨架"；落盘拆成两条线：**assets 由系统直落 `prototype_work/assets/`（模型零拷贝），骨架落 `_seeds/`（模型 read 用）**。

---

## 模块结构

```
src/agent/prototype_prompt.rs
├── 常量区：TABLER 资产 include_bytes! 表 + 六骨架 include_str! 表
├── pub async fn write_assets(ws)   ← 新增：资产直落 prototype_work/assets/
├── pub async fn write_seeds(ws)    ← 改造：骨架 + blueprint 落 _seeds/
├── pub const KICKOFF_PROMPT        ← 措辞更新（步骤 03 一并）
└── pub fn build_prototype_system_prompt(...)  ← 改写（步骤 03）
```

---

## 核心定义

```rust
/// Tabler 官方构建产物（vendor，MIT），worker 直落 prototype_work/assets/，模型零拷贝
const TABLER_CSS: &[u8] = include_bytes!("templates/prototype/assets/css/tabler.min.css");
const TABLER_THEMES_CSS: &[u8] = include_bytes!("templates/prototype/assets/css/tabler-themes.min.css");
const TABLER_VENDORS_CSS: &[u8] = include_bytes!("templates/prototype/assets/css/tabler-vendors.min.css");
const TABLER_JS: &[u8] = include_bytes!("templates/prototype/assets/js/tabler.min.js");

/// (落盘相对路径, 内容)——落盘基点 = prototype_work/assets/
const TABLER_ASSETS: &[(&str, &[u8])] = &[
    ("css/tabler.min.css", TABLER_CSS),
    ("css/tabler-themes.min.css", TABLER_THEMES_CSS),
    ("css/tabler-vendors.min.css", TABLER_VENDORS_CSS),
    ("js/tabler.min.js", TABLER_JS),
];

/// 六页裁剪骨架（Tabler 原版结构与类名，≤200 行/页）——模型 read 的白名单来源
const PAGE_SKELETONS: &[(&str, &str)] = &[
    ("home.html", SEED_PAGE_HOME),
    ("list.html", SEED_PAGE_LIST),
    ("detail.html", SEED_PAGE_DETAIL),
    ("form.html", SEED_PAGE_FORM),
    ("sign-in.html", SEED_PAGE_SIGN_IN),
    ("empty.html", SEED_PAGE_EMPTY),
];
// 每个 SEED_PAGE_* = include_str!("templates/prototype/pages/xxx.html")

/// 资产直落 prototype_work/assets/（模型零拷贝——Tabler 资产量大，
/// 复制环节收归系统，杜绝旧方案"模型忘复制样式表"翻车点）
pub async fn write_assets(ws: &WorkspaceFs) -> anyhow::Result<()>
// 函数体：遍历 TABLER_ASSETS 逐件 ws.write(&format!("assets/{path}"), content)

/// 种子落 _seeds/：六骨架 + blueprint 模板（模型开工先 read，作为标记结构与类名白名单）
pub async fn write_seeds(ws: &WorkspaceFs) -> anyhow::Result<String>
// 函数体：PAGE_SKELETONS + blueprint-template → _seeds/，返回 SEEDS_DIR
```

路径常量变化：

```rust
pub const PROTOTYPE_WORK_DIR: &str = "prototype_work";          // 不变
pub const ASSETS_DIR: &str = "prototype_work/assets";           // 新增
pub const SEEDS_DIR: &str = "prototype_work/_seeds";            // 不变
```

---

## 调用关系

```
runner::run_prototype_job
  ├─ prototype_prompt::write_assets(&ws)   → prototype_work/assets/{css,js}/...
  ├─ prototype_prompt::write_seeds(&ws)    → prototype_work/_seeds/{六骨架, blueprint-template.md}
  └─ build_prototype_system_prompt(...)    → 系统提示词（引用 _seeds 路径与 assets 引用约定）
        ↓
   LoopEngine.run(session, KICKOFF_PROMPT)
        ↓
   模型：read _seeds/*.html → 派生页面（只改内容）→ 落笔 prototype_work/*.html
```

---

## 设计要点

1. **assets 落点在 `prototype_work/` 内而非 workspace 根**：登记搬运（`register_prototype`）按目录整体搬运 `prototype_work/` → `artifacts/prototype/baseline{n}/`，assets 随产物流转，产物目录自包含、iframe 预览零改动（ADR-021 预览链路不动的前提）
2. **`_seeds/` 排除搬运的既有行为保留**：`register_prototype` 现有实现排除 `_seeds/`，骨架不进产物目录；本步骤不改该逻辑，步骤 04 核对
3. **收窄说明（相对 ADR-023"全套 demo 页作参考页"）**：参考页即六骨架本身，不 vendor 全套 demo 页——demo 单页 300-460KB，模型 read 一次即数十万 token 上下文，上下文安全不可接受；白名单 = 六骨架中出现的类名组合，覆盖面已足够列表/详情/表单/导航类页面派生，实测不够再增量补裁剪骨架
4. **include_bytes! 编译期嵌入**：binary 预计 +~1.1MB，worker 自包含、rsync 部署流程不变（ADR-023 决策 1）
