# 步骤 03：系统提示词白名单纪律改写 + KICKOFF 更新

> 文件：`src/agent/prototype_prompt.rs`
> 依赖：[步骤 02](./02-seed-embedding-and-write.md)（可并行：[步骤 04](./04-runner-and-register-check.md)）

---

## 目标

`build_prototype_system_prompt` 的视觉纪律段从"design.css 组件类"改写为"Tabler 骨架白名单"表述；`KICKOFF_PROMPT` 措辞同步。

---

## 核心定义（提示词关键段落措辞，编码时按此落笔）

```rust
// build_prototype_system_prompt 中的三处改写（伪代码 = 段落文本占位）：

// ① 开工流程第 1 步：读种子
// 旧："用 workspace_files read 读取 {seeds_dir}/ 全部文件（design.css 设计系统…）"
// 新：用 workspace_files read 读取 {seeds_dir}/ 下的全部页面骨架与 blueprint 模板，
//     骨架即视觉与结构的唯一权威——新页面必须从最相近的骨架派生

// ② 视觉纪律段（替换旧"视觉基线三连"）
// 新（硬约束）：
//   - 严格沿用种子骨架的标记结构与类名，只改文案/数据/条目数，禁止改类名、
//     禁止自造样式、禁止自造类名组合
//   - 只允许使用种子骨架中已出现的类名组合；需要骨架没有的组件时，
//     先说明并以既有骨架中最相近的结构变通，禁止凭记忆脑补 Tabler 类名
//   - 每页 <head> 按骨架原样引用：assets/css/tabler.min.css、
//     assets/css/tabler-themes.min.css、assets/css/tabler-vendors.min.css（相对路径），
//     需要交互的页面引入 assets/js/tabler.min.js；禁止任何外链与第三方库
//   - 状态/语义色沿用骨架 badge 用法，用色克制；间距与层次对齐骨架既有节奏

// ③ 输出契约段
// 删除："将 _seeds/design.css 复制为 {work_dir}/design.css…"
// 新：静态资产由系统预置于 {work_dir}/assets/，页面一律以相对路径引用，
//     禁止复制/移动/修改 assets/ 下任何文件

// KICKOFF_PROMPT 措辞：
// "请开始执行：先读取种子骨架，落盘 blueprint.md，再逐页产出原型 HTML
//  （严格沿用骨架结构与类名，assets 已由系统预置），完成后输出一句话总结收口。"
```

保留不动：三步方法论骨架（①读种子 ②先蓝图后页面 ③覆盖矩阵全覆盖）、布局纪律段（8pt 栅格/灰度层次/语义色克制）、PRD 全文 + 两段索引装配、收口表述。

---

## 调用关系

```
runner::run_prototype_job ──→ build_prototype_system_prompt(&inputs, &seeds_dir)
                                   │（seeds_dir 语义不变，仍为 _seeds/ 相对路径）
                                   └→ 提示词文本：白名单纪律 + assets 预置声明 + 覆盖矩阵
```

---

## 设计要点

1. **白名单优于枚举速查**：不往提示词塞高频类名速查表（上下文贵且会漂），以"骨架中已出现的类名组合"为白名单 + 违规时按骨架变通——实测仍有脑补漏网，再在步骤 07 验收后决定是否补速查表（预案，非本期）
2. **"禁止改 assets"显式成文**：旧方案的翻车点是模型忘复制样式表；新方案翻车点是模型自作聪明重写 assets，两向都堵死
3. **保留 022 的轻量布局方法论注入**：8pt 栅格、留白即分组、语义色克制——这是骨架锁死不了的组装层纪律，与 Tabler 范式不冲突
