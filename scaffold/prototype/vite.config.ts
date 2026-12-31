import { defineConfig } from "vite"
import react from "@vitejs/plugin-react"
import tailwindcss from "@tailwindcss/vite"
import { glob } from "glob"
import { resolve } from "node:path"
import { fileURLToPath } from "node:url"
import { readdirSync, readFileSync, writeFileSync, mkdirSync, rmSync, existsSync } from "node:fs"

// 项目根（vite.config 以 ESM 加载，无 __dirname）
const root = fileURLToPath(new URL(".", import.meta.url))

// vite v8 会把 MPA html 按源码相对路径镜像到 dist/src/pages/<page>/，
// 本插件在收尾时归一为输出契约 dist/<page>/index.html，并同步改写相对资源引用深度
// （镜像路径恒为 dist 下 3 层 → 引用前缀 "../../../"，归一后 1 层 → "../"）
function flattenPagesOutput() {
  return {
    name: "flatten-pages-output",
    closeBundle() {
      const pagesDir = resolve(root, "dist/src/pages")
      if (!existsSync(pagesDir)) return
      for (const page of readdirSync(pagesDir)) {
        const from = resolve(pagesDir, page, "index.html")
        const toDir = resolve(root, "dist", page)
        mkdirSync(toDir, { recursive: true })
        const html = readFileSync(from, "utf8").replaceAll("../../../", "../")
        writeFileSync(resolve(toDir, "index.html"), html)
      }
      rmSync(resolve(root, "dist/src"), { recursive: true, force: true })
    },
  }
}

// MPA 多入口：src/pages/*/index.html 全部注册，产物 dist/<page>/index.html
// base './'：dist 相对引用——iframe 目录级预览 / 任意子路径部署的前置
export default defineConfig({
  base: "./",
  plugins: [react(), tailwindcss(), flattenPagesOutput()],
  resolve: {
    alias: {
      "@": resolve(root, "src"),
    },
  },
  build: {
    rollupOptions: {
      input: Object.fromEntries(
        glob.sync("src/pages/*/index.html", { cwd: root }).map((f) => {
          const name = f.split("/")[2]
          return [name, resolve(root, f)]
        }),
      ),
    },
  },
})
