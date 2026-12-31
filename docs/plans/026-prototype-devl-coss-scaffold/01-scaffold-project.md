# 步骤 01：脚手架工程一次性搭建

> 文件：`scaffold/prototype/`（新增目录，进仓；node_modules/.gitignore 不进仓）
> 依赖：无（本步骤为一次性构建操作 + 产物进仓，后续步骤只消费它）

---

## 目标

在仓库根建好全预装脚手架模板：vite MPA 工程 + coss 基础件 + devl 42 screens/37 blocks/149 components 全量预装 + 组件索引 + 已知坑修复。本步骤是人工/一次性操作（非业务代码），产出进仓后其余步骤零变更。

---

## 模块结构

```
scaffold/prototype/
├── package.json               ← vite + react 19 + ts + tailwind v4 + coss 依赖树
├── vite.config.ts             ← MPA 多入口
├── tsconfig.json
├── registry-index.json        ← 组件索引（自动生成）
├── .gitignore                 ← node_modules / dist
├── LICENSE-registry.md        ← 许可来源记录（devl MIT / coss registry MIT / bklit MIT）
├── docs/                      ← devl SKILL.md + coss 组装要点精选（蒸馏源，供维护者参考）
├── tools/gen-registry-index.mjs ← 索引生成脚本（一次性）
└── src/
    ├── main.css               ← tailwind v4 入口 + coss token（CSS 变量）
    ├── lib/                   ← cn() 等惯用助手
    ├── components/ui/         ← coss 56 基础件
    ├── screens/               ← devl 42 screens（每 screen 一目录）
    ├── blocks/                ← devl 37 blocks
    └── pages/
        ├── index/             ← 主线入口页（dashboard 型 screen 实例，agent 的范式样例）
        │   ├── index.html
        │   ├── main.tsx
        │   └── Page.tsx
        └── list/              ← 预置第二个示例页（列表型），供参照
```

---

## 核心定义

vite.config.ts（MPA 关键配置，伪代码级）：

```ts
export default defineConfig({
  base: "./", // dist 相对引用——iframe 预览/任意子路径部署的前置
  build: {
    rollupOptions: {
      // 多页入口：src/pages/*/index.html 全部注册，产物 dist/<page>/index.html
      input: Object.fromEntries(
        glob.sync("src/pages/*/index.html").map((f) => {
          const name = f.split("/")[2]
          return [name, resolve(__dirname, f)]
        }),
      ),
    },
  },
})
```

页面约定（每页三件，agent 落笔的单元）：

```tsx
// src/pages/<page>/index.html —— 仅壳：<div id="root"> + <script src="./main.tsx">
// src/pages/<page>/main.tsx —— createRoot 挂 Page，coss 主题类挂 <html>
// src/pages/<page>/Page.tsx —— 页面本体：从 screens/blocks/components 组装，只改内容不改结构
```

registry-index.json 条目结构：

```jsonc
[
  {
    "name": "dashboard-01",
    "kind": "screen",            // screen | block | component
    "path": "src/screens/dashboard-01/index.tsx",
    "summary": "统计驾驶舱：KPI 卡×4 + 图表区 + 最近活动列表",
    "deps": ["chart", "card"]    // registryDependencies 提炼
  }
]
```

---

## 操作清单（一次性命令序列）

1. `npm create vite@latest` 基座（react-ts 模板）→ 追加 tailwind v4
2. `npx shadcn@latest init @coss/style`——coss 全量 init（56 基础件 + token + 字体）
3. devl 全量安装：配命名空间 `"@devl": "https://devl.dev/r/{name}.json"` 后按官网清单逐类 `npx shadcn@latest add @devl/<slug>`（42 screens + 37 blocks + 149 components；逐批执行并核对落盘数）
4. 已知坑修复（一次做进模板）：默认字体 bug（font-mono class 手改一处）；Base UI 版本 pin 统一到 1.9（chat 等件会降级，装完后 `npm ls @base-ui-components/react` 核对并锁定 package.json）
5. `src/pages/index/`、`src/pages/list/` 两个示例页手作（dashboard screen 实例 + 列表 screen 实例），`npm run build` 本地跑通 dist 预览
6. `node tools/gen-registry-index.mjs` 生成 registry-index.json（扫 src/{screens,blocks,components} 目录 + 读各文件头部注释/官网 summary 映射）
7. LICENSE-registry.md 记录：devl MIT、coss registry（apps/ui 拷入部分）MIT、bklit MIT、vendor 日期与来源版本

---

## 设计要点

1. **MPA 而非 SPA+router**：延续"入口唯一 index.html + 相对引用 + 页面间 `<a href>` 跳转"的既有输出契约，iframe 目录级预览零改动；agent 落笔单元（一个页面目录三件）与旧"一页一 HTML"心智同构，任务形态不变
2. **全量预装而非按需安装**：ADR-024 决策 2——脚手架即白名单，agent 只读不装，离线确定；vite tree-shake 未引用组件控制 dist 体积
3. **索引进仓不上传**：registry-index.json 由脚本从落盘源码自动生成，源码与索引永不错位；提示词注入该索引，agent 按索引点单 read 源码
4. **许可合规动作前置到本步骤**：只走 shadcn registry/CLI 拷入（MIT），LICENSE-registry.md 是审计凭据；禁从 coss 仓库非 registry 目录抄码
