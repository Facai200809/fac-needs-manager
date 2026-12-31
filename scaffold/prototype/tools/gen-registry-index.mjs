#!/usr/bin/env node
// registry-index.json 生成器（一次性维护工具）
// 扫 src/{screens,blocks,components} 落盘源码 + 内嵌官网 summary 映射，产出组件索引。
// 约定：源码与索引永不错位——源码变更后重跑本脚本即可；索引进仓不上传。
// 用法：node tools/gen-registry-index.mjs

import { readdirSync, readFileSync, statSync, existsSync, writeFileSync } from "node:fs"
import { join, relative } from "node:path"
import { fileURLToPath } from "node:url"

// 项目根 = tools/ 的上一级（脚本位于 tools/ 内，与调用 cwd 无关）
const root = fileURLToPath(new URL("..", import.meta.url))

// 官网 summary 映射（vendor 日期 2026-12-31，来源 https://devl.dev/llms.txt）
// 后续 devl 官网清单有增删时，同步更新本表再重跑生成。
const SUMMARY = {}

// 载入 summary：优先读 docs/registry-summary.json（vendor 维护），缺失则留空
const summaryPath = join(root, "docs", "registry-summary.json")
if (existsSync(summaryPath)) {
  Object.assign(SUMMARY, JSON.parse(readFileSync(summaryPath, "utf8")))
}

// bklit 图表组件：本体在 src/components/charts/（含内部实现文件），索引只收 17 个图表入口
// name 沿用 devl 页面命名（bklit-*），path 指向 bklit registry 落盘文件
const BKLIT_COMPONENTS = {
  "bklit-area-chart": "src/components/charts/area-chart.tsx",
  "bklit-bar-chart": "src/components/charts/bar-chart.tsx",
  "bklit-candlestick-chart": "src/components/charts/candlestick-chart.tsx",
  "bklit-choropleth-chart": "src/components/charts/choropleth/choropleth-chart.tsx",
  "bklit-composed-chart": "src/components/charts/composed-chart.tsx",
  "bklit-funnel-chart": "src/components/charts/funnel-chart.tsx",
  "bklit-gauge-chart": "src/components/charts/gauge.tsx",
  "bklit-heatmap-chart": "src/components/charts/heatmap/heatmap-chart.tsx",
  "bklit-line-chart": "src/components/charts/line-chart.tsx",
  "bklit-live-line-chart": "src/components/charts/live-line-chart.tsx",
  "bklit-pie-chart": "src/components/charts/pie-chart.tsx",
  "bklit-radar-chart": "src/components/charts/radar-chart.tsx",
  "bklit-ring-chart": "src/components/charts/ring-chart.tsx",
  "bklit-sankey-chart": "src/components/charts/sankey/sankey-chart.tsx",
  "bklit-scatter-chart": "src/components/charts/scatter-chart.tsx",
  "bklit-sparkline": "src/components/charts/sparkline.tsx",
  "bklit-sunburst-chart": "src/components/charts/sunburst-chart.tsx",
}

// 从源码 import 提炼 coss 基础件依赖（@/components/ui/*）
function extractUiDeps(src) {
  const deps = new Set()
  for (const m of src.matchAll(/from ["']@\/components\/ui\/([a-z0-9-]+)["']/g)) {
    deps.add(m[1])
  }
  return [...deps].sort()
}

// 目录约定：screens/blocks 每条目一目录（<slug>/index.tsx），components 单文件（<slug>.tsx）
function scanDir(dir, kind) {
  const abs = join(root, "src", dir)
  if (!existsSync(abs)) return []
  return readdirSync(abs).flatMap((entry) => {
    const entryPath = join(abs, entry)
    if (statSync(entryPath).isDirectory()) {
      const file = join(entryPath, "index.tsx")
      if (!existsSync(file)) return []
      return [{
        name: entry, kind,
        path: relative(root, file),
        summary: SUMMARY[entry] ?? "",
        deps: extractUiDeps(readFileSync(file, "utf8")),
      }]
    }
    if (!entry.endsWith(".tsx")) return []
    return [{
      name: entry.replace(/\.tsx$/, ""), kind,
      path: relative(root, entryPath),
      summary: SUMMARY[entry.replace(/\.tsx$/, "")] ?? "",
      deps: extractUiDeps(readFileSync(entryPath, "utf8")),
    }]
  })
}

// bklit 图表组件索引条目（path 已在 BKLIT_COMPONENTS 声明；charts/ 其余文件是内部实现，不入索引）
function bklitEntries() {
  return Object.entries(BKLIT_COMPONENTS).flatMap(([name, path]) => {
    const abs = join(root, path)
    if (!existsSync(abs)) return []
    return [{
      name, kind: "component", path,
      summary: SUMMARY[name] ?? "",
      deps: extractUiDeps(readFileSync(abs, "utf8")),
    }]
  })
}

const index = [
  ...scanDir("screens", "screen"),
  ...scanDir("blocks", "block"),
  ...scanDir("components", "component"),
  ...bklitEntries(),
].sort((a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name))

writeFileSync(join(root, "registry-index.json"), JSON.stringify(index, null, 2) + "\n")
console.log(`registry-index.json: ${index.length} entries`)
