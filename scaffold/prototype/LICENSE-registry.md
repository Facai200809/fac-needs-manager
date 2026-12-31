# LICENSE-registry.md — vendor 许可来源记录

> 本目录（`scaffold/prototype/`）全部第三方源码均经 shadcn CLI 从官方 registry 拷入，许可审计凭据。
> 红线（ADR-024）：只从 registry/CLI 拷入（MIT）；禁止从 coss 仓库非 registry 目录抄码（AGPL）。

| 来源 | 覆盖内容 | 许可 | vendor 日期 | 来源地址 |
|------|----------|------|-------------|----------|
| devl | `src/screens/`（42 screens）、`src/blocks/`（37 blocks）、`src/components/*.tsx`（133 components：目录清单 132 + 连带装入的 motion 件 shimmering-text） | MIT | 2026-12-31 | https://devl.dev/r/{name}.json |
| bklit | `src/components/charts/`（17 图表入口 + 其内部实现文件：area/bar/candlestick/choropleth/composed/funnel/gauge/heatmap/line/live-line/pie/radar/ring/sankey/scatter/sparkline/sunburst） | MIT | 2026-12-31 | https://ui.bklit.com/r/{name}.json |
| coss | `src/components/ui/`（56 基础件）、`src/lib/`、`src/hooks/`、`src/main.css` token | MIT | 2026-12-31 | https://coss.com/ui/r/{name}.json |

## vendor 版本

- 安装工具：`npx shadcn@latest`（当日 latest）
- 基座：vite 8 + react 19 + typescript 7 + tailwindcss 4（详见 package.json 精确版本）
- 字体：Inter 与 Geist Mono 均走 fontsource variable 包（coss init 默认的 `geist` 包是 Next 专用、无 CSS 入口，已在模板中替换为 `@fontsource-variable/geist-mono`）
- devl 清单快照：`docs/devl-SKILL.md` 与 `docs/registry-summary.json`（对应 https://devl.dev/llms.txt 2026-12-31 版，277 items 全库中本工程预装 228 installable）

## 重 vendor 操作

重复本目录搭建流程：参考 `docs/devl-SKILL.md`（安装命令与口径）+ `tools/gen-registry-index.mjs`（索引重生成）。源码变更后必须重跑索引生成，保持源码与 `registry-index.json` 一致。
