# coss 组装要点（蒸馏自 coss 官方方法论）

> 供维护者参考的组装规则精选；agent 落笔页面时同样受此约束。

## 组装优先级（项目红线，见根 AGENTS.md）

1. 复用项目已有组件 → 2. devl screens/blocks/components → 3. coss 基础件 → 4. 改造现成件 → 5. 才自造轮子。

## 基本规则

- **coss ui 即 Base UI**：组合扩展用 `render` prop，**不是** `asChild`。
  ```tsx
  <Button render={<a href="/other" />}>跳转</Button>
  ```
- **token 而非硬编码色值**：`bg-background` / `bg-card` / `text-muted-foreground` / `border` / `bg-primary` / `success` / `warning` / `destructive`。坚持 token，亮暗主题同源。
- **本项目背景口径**：组件背景统一 `bg-card`，禁 `bg-background`。
- **动画**：`motion/react` 弹簧；尊重 `useReducedMotion()`。液体件（goo filter）用 `useId` 生成的 filter id，改造时保留该模式。
- **自包含**：devl 条目之间互不 import，可自由改造；demo 数据与虚构品牌禁止带入真实产品 UI。
- **button 一律 coss 组件**：禁止同一页面混用原生 `<button>` 与 coss Button。

## 页面组装范式（本脚手架约定）

每页三件：`index.html`（壳：`<div id="root">` + `<script src="./main.tsx">`）→ `main.tsx`（createRoot 挂 Page，主题类挂 `<html>`）→ `Page.tsx`（从 screens/blocks/components 组装，只改内容不改结构）。

组件导入口径：

- screens：`@/screens/<slug>`（named export = PascalCase）
- blocks：`@/blocks/<slug>`
- devl/bklit components：`@/components/<slug>`
- coss 基础件：`@/components/ui/<name>`

索引口径：`registry-index.json`（name/kind/path/summary/deps）为唯一组件目录，按索引点单 read 源码。
