# 024-prototype-visual-baseline：原型视觉基线——shadcn 风格设计系统种子

> 决策依据：`decisions/022-prototype-visual-baseline.md`（Supersedes ADR-021 视觉定位）
> 验证命令：`cargo check` → `cargo test` → `python .agents/skills/facai-selfcheck/scripts/selfcheck.py` → 种子骨架浏览器人工验收

## 目标

原型产出的视觉从"中性文档感"升级为"shadcn 成品感"：新增 design.css 设计系统种子（零依赖零构建），四类页面骨架换 sidebar shell 布局，提示词去除自限表述并钉死"只用种子组件类"，spec 契约同步。输出契约（多文件纯 HTML / index.html 入口 / 相对引用 / prototype_work 落笔）与管线机制零改动。

## 架构总览

```
src/agent/templates/prototype/
  design.css        ← [新] shadcn 风格自包含设计系统（token + 组件类 + sidebar shell 布局类）
  base.html         ← [改] 布局骨架：sidebar shell 结构 + design.css 引用约定（样式段删除）
  page-list.html    ← [改] 列表页骨架：对齐 shell，改用组件类
  page-detail.html  ← [改] 详情页骨架：同上
  page-form.html    ← [改] 表单页骨架：同上
  blueprint-template.md ← [零改动] 蓝图契约不动
src/agent/prototype_prompt.rs ← [改] SEEDS 注册 design.css + 提示词去自限/注入视觉硬约束与布局方法论
spec/agent-contract.md        ← [改] prototype 管线行第 ③ 步表述同步（ADR-021/022）
src/test/shared/prototype_prompt.rs ← [改] 种子清单 + 提示词断言增删
src/test/worker/prototype_run.rs    ← [零改动] _seeds 断言对新种子集天然成立（验证步骤核对）
```

**零新增**：无新模块、无新依赖 crate、无 API/DB 变化（api-contract / database-contract 无改动）；gateway/worker/shared 全部零改动。

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|----------|------|
| 01 | [01-seeds-design-system.md](./01-seeds-design-system.md) | design.css 设计系统种子 + 四骨架重写（sidebar shell） | 无 |
| 02 | [02-prompt-visual-constraint.md](./02-prompt-visual-constraint.md) | prototype_prompt.rs：SEEDS 注册 + 提示词改写 | 01（引用的类名/文件名须先定稿） |
| 03 | [03-spec-contract-sync.md](./03-spec-contract-sync.md) | spec/agent-contract.md prototype 行同步 | 02（语义对齐） |
| 04 | [04-tests.md](./04-tests.md) | prototype_prompt 测试增删 + worker 测试核对 | 01、02 |
| 05 | [05-verify.md](./05-verify.md) | 全量验证 + 旧表述清理 + 种子人工验收 | 全部 |

## 依赖关系图

```
01 种子（css+骨架）──→ 02 SEEDS注册+提示词 ──→ 03 spec 同步 ─┐
                                    ├─→ 04 测试 ──────────┼─→ 05 全量验证
                                    └──────────────────────┘
```

## 约定（继承 coding-rule.md）

- 改动全落 agent 层模板/提示词 + spec + 测试，不触碰 shared/worker/gateway，依赖方向零变化
- 种子为编译期 `include_str!` 静态嵌入，运行零 fs 依赖（沿 ADR-021 既有机制，零新机制）
- CSS 侧约定：token 全部走 `:root` CSS 变量，组件类一律复用，页面骨架禁止内联样式段
- 注释中文、`//!` 模块头说明"为什么"；被取代的"低保真/中性样式"表述在 src 与 spec 内物理清除不留尸体（废弃红线）
