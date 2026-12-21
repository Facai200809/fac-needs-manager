# 步骤 03：spec/agent-contract.md 同步

> 文件：`spec/agent-contract.md`（prototype 管线装配行）
> 依赖：[步骤 02](./02-prompt-visual-constraint.md)（提示词最终语义）

---

## 目标

行为契约与 ADR-022 对齐：prototype 行第 ③ 步表述与 ADR 引用更新，旧"低保真/不追视觉高保真"表述清除。

---

## 改动点（单行）

`spec/agent-contract.md` 「prototype 管线装配（ADR-021）」行：

```
旧：③ 低保真可点击即止（真实感内容禁 Lorem Ipsum、可点击导航/表单流、行为注释；不追视觉高保真）
新：③ 可点击即止（真实感内容禁 Lorem Ipsum、可点击导航/表单流、行为注释）+ 视觉基线由种子
    设计系统钉死（ADR-022）：种子含 design.css（shadcn 风格自包含设计系统，零依赖零构建）
    与 sidebar shell 布局的 base/list/detail/form 四骨架；视觉一律使用 design.css 组件类与
    token 禁自造配色/圆角/阴影；输出契约追加"复制 _seeds/design.css 至落笔目录并以
    <link> 引入、禁止页面内联样式段"；布局方法论（8pt 栅格/灰度层次/语义色克制）内化于提示词

行首标题：prototype 管线装配（ADR-021） → prototype 管线装配（ADR-021/022）
```

---

## 设计要点

1. **契约描述的是"行为可核查的锚点"**：design.css 文件名、搬运指令、禁内联样式——这三点是测试与 review 能 grep 到的确定性锚点，其余视觉细节归种子文件本身
2. **api-contract / database-contract 零改动**：本次无端点、DTO、表变化
