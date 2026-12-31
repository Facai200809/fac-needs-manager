# 步骤 05：提示词重写与 Tabler 种子删除

> 文件：`src/agent/prototype_prompt.rs`（重写）、`src/agent/templates/prototype/`（删 assets/ pages/、留 blueprint-template.md 微调）
> 依赖：[步骤 01](./01-scaffold-project.md)（registry-index.json 在场）

---

## 目标

输入装配与提示词从"Tabler 骨架白名单"改写为"脚手架组装白名单"；Tabler 资产族物理删除；输出契约改为 MPA 页面目录约定。

---

## 模块结构

```
src/agent/
├── prototype_prompt.rs                    ← 重写
└── templates/prototype/
    ├── blueprint-template.md              ← 保留，微调（页面文件 → src/pages/<name>/ 口径）
    ├── assets/                            ← 物理删除（Tabler 四件）
    └── pages/                             ← 物理删除（六页骨架）
```

---

## 核心定义

```rust
//! prototype_prompt.rs 重写要点（保留 collect_inputs / PrototypeInputs 不动）：

/// 开工消息更新：读脚手架索引与示例页 → blueprint → 逐页组装 → build 收口
pub const KICKOFF_PROMPT: &str = "请开始执行：先读脚手架 registry-index.json 与示例页 \
（src/pages/index/、src/pages/list/）熟悉组装范式，落盘 blueprint.md，再逐页组装 \
（从最相近 screen/block 派生只改内容），每完成一批调 prototype_build 验证，\
全部通过后输出一句话总结收口。";

/// 脚手架组件索引（编译期嵌入，注入系统提示词；源 = 步骤 01 的自动生成产物）
const REGISTRY_INDEX: &str = include_str!("../../scaffold/prototype/registry-index.json");

/// 删除：TABLER_* 常量组、TABLER_ASSETS、SEED_PAGE_*、PAGE_SKELETONS、
///       write_assets、write_seeds（连同 seeds_dir 概念一并消失）

/// 系统提示词重写（骨架结构保留：三步方法论段 → 输出契约段 → 索引段 → PRD 全文段）：
pub fn build_prototype_system_prompt(inputs: &PrototypeInputs) -> String {
    // 段落要点（措辞落地时对齐 ADR-024 决策 3 白名单纪律）：
    // 【角色】产品原型工程师，vite+React 工程，视觉基座 = devl+coss 脚手架钉死
    // 【开工流程】① 先读 registry-index.json 与两个示例页掌握范式（零成本熟悉期）
    //            ② blueprint.md 先行（blueprint-template.md 契约，页面 = src/pages/<name>/）
    //            ③ 覆盖矩阵全覆盖（保留 ADR-021 纪律原文）
    //            ④ 每完成一批调 prototype_build，报错修复后重跑
    // 【组装纪律（硬约束）】
    // - 新页面从最相近 screen/block 派生：先 read 其源码再落笔，只改文案/数据/条目数
    // - 禁止凭记忆脑补组件 props 与类名；需要新组件先 read registry 源码
    // - 图表用 screens 已有的 bklit 图表件承载，统计页尽量图表化少用表格（用户决议 2026-12-31）
    // - 页面间跳转用相对 <a href>（dist/<page>/index.html 语义）
    // 【输出契约】
    // - 每页一个目录 src/pages/<page>/（index.html + main.tsx + Page.tsx），页面名小写 kebab
    // - 主线入口页 = src/pages/index/（预置示例页在此基础上改）
    // - 禁止改 src/components、src/screens、src/blocks 下的组件源码（只读白名单）
    // - 禁止读写 node_modules/、dist/；禁止改 vite.config / package.json / tsconfig
    // - 交互状态用组件自身 state，允许 useState/useMemo 等基础 hooks
    // 【registry 组件索引】{REGISTRY_INDEX}
    // 【需求条目索引 / 其余产物索引 / PRD 全文】保留原文结构
}
```

blueprint-template.md 微调点：`页面（文件名）`列 → `页面（src/pages/<name>/）`；其余段落（迭代记录/覆盖矩阵/未承载声明）不动。

---

## 调用关系

```
runner（步骤 06）
  └─▶ prototype_prompt::collect_inputs(...)          # 不动
  └─▶ prototype_prompt::build_prototype_system_prompt(&inputs)
          └─ 内嵌 REGISTRY_INDEX（include_str 编译期）
  └─▶ engine.run(session, KICKOFF_PROMPT)
```

---

## 设计要点

1. **索引常驻提示词而非让模型自己读**：277 行目录是点单菜单，常驻换来"每页装配只读点过的 2~4 个源文件"——token 经济与 MCP get_item 等价（ADR-024 决策 2），blueprint 阶段零源码阅读
2. **组件源码只读白名单**：coss/devl 源码是视觉一致性的根，模型改了就破坏"模板填空"哲学；纪律措辞对齐 ADR-023 时代白名单纪律的换代表述
3. **图表引导顺带落地**：用户 2026-12-31 决议（统计页图表化 + dashboard 驾驶舱）写进组装纪律，bklit 图表件随 screens 在场，引导不再是被禁行为
4. **删除彻底**：Tabler 常量/骨架/write_assets/write_seeds 连根删（coding-rule §7 无尸体红线）；seeds_dir 概念消失，函数签名相应收窄
