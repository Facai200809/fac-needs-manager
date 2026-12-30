# 步骤 01：vendor Tabler 资产 + 删旧种子 + 六页骨架裁剪

> 文件：`src/agent/templates/prototype/`
> 依赖：无

---

## 目标

Tabler 官方构建产物进仓作为编译期嵌入源；旧 design.css 种子族物理删除；产出六页裁剪骨架。

---

## 模块结构

```
src/agent/templates/prototype/
├── assets/            ← 新增：vendor 四件（css×3 + js×1）
├── pages/             ← 新增：六页骨架
├── blueprint-template.md  ← 保留，微调
├── design.css         ← 删除
├── base.html          ← 删除
├── page-list.html     ← 删除
├── page-detail.html   ← 删除
└── page-form.html     ← 删除
```

---

## 核心定义

资产清单（来源 `/tmp/tabler-eval/live/dist/`，vendor 时逐件重下并核对体积）：

```
assets/css/tabler.min.css        780KB
assets/css/tabler-themes.min.css  12KB
assets/css/tabler-vendors.min.css 28KB
assets/js/tabler.min.js          264KB
```

不进种子：`tabler-flags.min.css`（24KB，旗帜场景无用）、`tabler-theme.min.js`（4KB，demo 主题切换器）、`dist/libs/`（apexcharts/maps/tom-select/calendar 等全部第三方 libs）、`preview/css/demo.min.css`。

---

## 调用关系

本步骤纯静态资产动作，无代码调用关系；产物被步骤 02 的 `include_bytes!`/`include_str!` 消费。

---

## 设计要点

1. **vendor 官方已构建产物而非本地 SCSS 构建**：Tabler 品牌色可经 CSS 变量覆盖（`--tblr-primary` 等），构建需求不成立，避免引入 Node/pnpm 工具链（ADR-023 备选对比结论）
2. **每页骨架裁剪硬标准**（编码时执行，验收据此核对）：
   - ≤200 行/页；保留 Tabler 原版 `<link>`/`<script>` 引用方式，路径改写为 `assets/css/...`、`assets/js/...` 相对引用
   - 剥离：demo 页的变体重复段（每类组件只留一套）、demo banner、赞助/文档外链、主题切换按钮、第三方 libs 的 `<script>` 与依赖其 DOM 的段落
   - 表单页只用原生 `input/select/textarea`（class 沿用 Tabler），禁 tom-select 等增强控件
   - `sign-in.html` 从 demo 原版裁剪（本身最干净，~1.4k 行 → ≤120 行）
   - 骨架中的示例文案改中文真实感示例（禁 Lorem Ipsum），让模型 read 时直接模仿语感
3. **blueprint-template.md 微调**：模板结构与迭代记录段不变；措辞中"design.css"相关引用改为"Tabler 种子骨架"表述
4. **LICENSE 合规**：`src/agent/templates/prototype/assets/LICENSE-Tabler.txt` 落一份 MIT 许可文本 + 来源版本说明（vendor 日期、取自 preview.tabler.io 构建版本）
