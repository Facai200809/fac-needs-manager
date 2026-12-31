# 实现计划：原型视觉基座切换 devl+coss 脚手架（ADR-024）

> 决策依据：`decisions/024-prototype-devl-coss-scaffold.md`（Supersedes 已删除的 ADR-023 Tabler 基线；ADR-021 管线机制不变）
> 验证命令：`cargo test` + selfcheck 通过；本地生成一次原型人肉验收（观感由用户判定）

## 目标

原型产物从"多文件纯 HTML"切换为"vite+React+TS+Tailwind v4 工程构建后的 dist"：全预装 devl+coss 脚手架落位 workspace，agent 读源码组装 TSX 页面，新增 prototype_build 构建回环工具，收口构建 dist 登记、iframe 预览不变。管"产品能用"的部分（入口/装配/触发/登记/预览语义）零改动。

## 架构总览

```
scaffold/prototype/            ← 新增：预装脚手架模板（进仓，node_modules/.gitignore）
├── package.json               ← vite+react19+ts+tailwind v4，scripts.build = "tsc -b && vite build"
├── vite.config.ts             ← base:'./' + MPA：glob src/pages/*/index.html 为入口
├── registry-index.json        ← 全量组件索引（name/kind/path/summary/deps），提示词注入源
├── docs/                      ← devl/coss 精选文档 vendor（组装方法论蒸馏源）
└── src/
    ├── components/            ← coss 基础件（CLI 拷入，MIT）
    ├── screens/               ← devl 42 screens（CLI 拷入，MIT）
    ├── blocks/                ← devl 37 blocks（CLI 拷入，MIT）
    ├── pages/<page>/          ← 页面约定：index.html + main.tsx + Page.tsx（index = 主线入口）
    └── pages/index/           ← 预置示例页，agent 生成的起点范式

src/agent/prototype_support.rs ← 新增：npm_exec / run_build / ensure_node_modules（worker 经 worker→agent 合法依赖复用）
src/agent/prototype_prompt.rs  ← 重写：删 Tabler 常量组与 write_assets/write_seeds，registry index 注入 + MPA 输出契约
src/agent/tools/prototype_build.rs ← 新增工具；tools/mod.rs：ToolContext 加 prototype_build 注入位 + prototype() registry 双件
src/worker/scaffold.rs         ← 新增：install_scaffold（脚手架→workspace 拷贝，脚手架读取豁免点）
src/worker/runner.rs           ← prototype 分支改造：落位/预飞/注入/收口 build→dist 登记
src/agent/templates/prototype/ ← Tabler assets/与 pages/ 物理删除；blueprint-template.md 保留微调
src/shared/config.rs           ← [prototype] 段：scaffold-root / npm-path / build-timeout-secs
```

## 步骤索引

| 步骤 | 文件 | 内容摘要 | 依赖 |
|------|------|----------|------|
| 01 | [01-scaffold-project.md](./01-scaffold-project.md) | 脚手架工程一次性搭建（vite MPA + coss + devl 全量 + 索引生成 + 已知坑修复） | 无 |
| 02 | [02-config-and-rules.md](./02-config-and-rules.md) | [prototype] 配置段 + domain-extra-rule §2 豁免注记 | 无 |
| 03 | [03-worker-scaffold.md](./03-worker-scaffold.md) | worker/scaffold.rs：install_scaffold 落位 | 01, 02 |
| 04 | [04-prototype-build-tool.md](./04-prototype-build-tool.md) | prototype_support 构建执行体 + prototype_build 工具 + LoopEngine 注入 | 02 |
| 05 | [05-prompt-rewrite.md](./05-prompt-rewrite.md) | 提示词重写 + Tabler 种子删除 + blueprint 微调 | 01 |
| 06 | [06-runner-rewire.md](./06-runner-rewire.md) | runner 装配与收口改造（落位/预飞/注入/build→dist 登记） | 03, 04, 05 |
| 07 | [07-tests-update.md](./07-tests-update.md) | 测试全量更新 + 新增 | 06 |
| 08 | [08-contract-docs-acceptance.md](./08-contract-docs-acceptance.md) | 契约/架构文档同步 + 自检验收 + 2-Cards 部署注记 | 07 |

依赖关系（01 与 02/04 可并行起步）：

```
01 ──┬── 03 ──┐
     └── 05 ──┤
02 ──┬── 03   ├── 06 ── 07 ── 08
     └── 04 ──┘
```

## 范围外（明确不做）

- 模板选择参数（templateId）：用户已决策先不做（2026-12-31 评估）
- 对话式迭代 instruction 分支：维持 ADR-021 占位桩不动
- gateway/api/prototype.rs、前端页面：零改动（预览链路对 dist 与纯 HTML 目录同构）
- payload 结构：不变（baselineId + instruction 占位）

## 约定（继承 coding-rule.md）

- 依赖方向：worker→agent→shared 白名单内；**构建执行体放 agent 层**（工具在 agent，worker 复用它），脚手架磁盘读取留 worker（§2 豁免点）
- 错误 `?` 传播，anyhow；工具层错误走 ToolResult::error 文本回喂模型
- 日志 tracing 结构化；配置三处同步（结构体 / 部署文档 / ARCHITECTURE.md）
- 注释中文说"为什么"；删除 Tabler 资产彻底删净，不留尸体
