# 步骤 02：prototype_prompt.rs——SEEDS 注册 design.css + 提示词改写

> 文件：`src/agent/prototype_prompt.rs`
> 依赖：[步骤 01](./01-seeds-design-system.md)（design.css 文件名与组件类名已定稿）

---

## 目标

种子清单注册 design.css；系统提示词删除"不做视觉高保真/中性默认样式"自限表述，改为视觉硬约束 + 轻量布局方法论，并把 design.css 搬运钉进输出契约。

---

## 模块结构

```
src/agent/prototype_prompt.rs   ← 单文件改动，三处：种子常量 / 提示词文本 / 模块头注释
```

---

## 核心定义

### ① 种子注册（伪代码）

```rust
//! 模块头注释更新：三步方法论表述随 ADR-022 修订——第 3 步
//! "低保真可点击即止" → "可点击即止 + 视觉基线由种子设计系统钉死"

const SEED_DESIGN_CSS: &str = include_str!("templates/prototype/design.css");

// SEEDS 追加一项（落盘名即 prototype_work/ 内引用名，二者必须同名）
const SEEDS: &[(&str, &str)] = &[
    ("blueprint-template.md", SEED_BLUEPRINT),
    ("design.css", SEED_DESIGN_CSS),   // 新增
    ("base.html", SEED_BASE_HTML),
    ("page-list.html", SEED_PAGE_LIST),
    ("page-detail.html", SEED_PAGE_DETAIL),
    ("page-form.html", SEED_PAGE_FORM),
];
```

### ② build_prototype_system_prompt 文本改写（段落级伪代码）

```
【开工流程】段——第 1 步读种子保留；第 4 步整体替换：
  旧：低保真可点击即止：……不做视觉高保真（不要复杂样式/动画/第三方依赖），中性默认样式即可
  新：可点击即止 + 视觉基线钉死三连：
      a. 视觉一律使用 design.css 的组件类与 token，禁止自造配色/圆角/阴影/边框
      b. 页面布局遵守布局方法论（见【布局纪律】段）
      c. 仍禁止动画与第三方依赖（保 ADR-021 零依赖契约，与"好看"不冲突）

【输出契约】段——追加一条：
  - 将 _seeds/design.css 复制为 {work_dir}/design.css，全部页面
    <link rel="stylesheet" href="design.css"> 引入，禁止任何页面内联样式段

【布局纪律】段——新增（蒸馏 Refactoring UI 核心，≤12 行）：
  - 间距 8 的倍数栅格，留白即分组（相邻内容近、分组之间远）
  - 层次靠字重与灰度，不靠字号堆叠；每页一个 h1
  - 状态语义用 badge，颜色克制（除语义色外只用灰阶）
  - 列表用 card/table 承载，空态用 .empty，操作按钮归右
  - 表单分区入 card，字段用 .field，主操作唯一
```

未提及的段落（三步方法论 1–3 步框架、覆盖矩阵、两段索引、PRD 全文、收口指引）逐字保留。

---

## 调用关系

```
write_seeds(ws)          ── SEEDS 多一项 → _seeds/design.css 落盘
build_prototype_system_prompt(&inputs, seeds_dir)
   └→ 文本含：视觉硬约束 + 搬运指令（design.css → work_dir）+ 布局纪律 + SEEDS_DIR 指引
        └→ 模型 read 种子 → 落笔页面（引用组件类）
```

---

## 设计要点

1. **搬运指令必须显式写进输出契约**：预览按登记目录服务，design.css 不在落笔目录 = 全站裸奔；"复制种子文件"是确定性动作，模型执行可靠，靠测试断言提示词含该指令兜底
2. **"禁止动画/第三方依赖"保留**：视觉升级不等于放开依赖面，ADR-021 方案 A 的零依赖收益（内网预览、生成稳定）原样守住；好看全部由 design.css 与布局纪律承载
3. **布局方法论独立成段而非揉进视觉约束**：种子管 token（写死的），方法论管页面组装（模型每次都要做的判断）——两层职责分离，模型检索时各自可寻址
4. **旧表述物理清除**：提示词文本与模块头注释中的"低保真/中性默认样式"不留尸体（废弃红线）
