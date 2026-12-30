# 实现计划：原型视觉基座切换 Tabler（ADR-023）

> 决策依据：`decisions/023-prototype-tabler-visual-baseline.md`（Supersedes 已删除的旧视觉基线 ADR）
> 资产来源：`/tmp/tabler-eval/live/`（官方演示站已构建产物，盘点已完成，vendor 前重校验体积）

## 目标

原型管线视觉基座从手写 design.css 种子切换为 Tabler 构建产物派生：worker 落盘 Tabler 资产与六页裁剪骨架，模型严格沿用骨架标记与类名只改内容。验证命令：`cargo test` + selfcheck 通过，本地生成一次原型人肉验收。

## 架构总览

```
src/agent/templates/prototype/          ← 全部编译期嵌入（include_bytes!/include_str!）
├── assets/                             ← Tabler 官方构建产物（vendor，~1.08MB）
│   ├── css/tabler.min.css              ← 主样式（必带）
│   ├── css/tabler-themes.min.css       ← 暗色主题（必带）
│   ├── css/tabler-vendors.min.css      ← 图标（必带）
│   └── js/tabler.min.js                ← 交互（必带）
├── pages/                              ← 六页裁剪骨架（≤200 行/页，Tabler 原版结构与类名）
│   ├── home.html                       ← 裁自 demo index（统计卡行 + 列表卡）
│   ├── list.html                       ← 裁自 demo users（筛选条 + 表格 + 分页）
│   ├── detail.html                     ← 裁自 demo profile（头部卡 + 信息分组卡）
│   ├── form.html                       ← 裁自 demo form-layout（原生控件）
│   ├── sign-in.html                    ← 裁自 demo sign-in（居中卡布局）
│   └── empty.html                      ← 裁自 demo empty + error-404（空态/错误占位）
└── blueprint-template.md               ← blueprint 输出契约模板（沿用，微调措辞）

src/agent/prototype_prompt.rs           ← 种子嵌入表 + write_assets/write_seeds + 系统提示词改写
src/worker/runner.rs                    ← run_prototype_job 装配点（改动极小）
src/test/worker/prototype_run.rs        ← 断言更新
src/test/shared/prototype_prompt.rs     ← 断言更新
spec/agent-contract.md                  ← prototype 管线行契约同步
ARCHITECTURE.md                         ← agent/worker 模块描述更新
```

删除（物理删除，不留尸体）：
- `src/agent/templates/prototype/design.css`
- `src/agent/templates/prototype/base.html`
- `src/agent/templates/prototype/page-list.html` / `page-detail.html` / `page-form.html`

## 步骤索引

| 步骤 | 文件 | 内容 | 依赖 |
|------|------|------|------|
| 01 | [01-vendor-assets-and-drop-old-seeds.md](./01-vendor-assets-and-drop-old-seeds.md) | vendor 四件资产 + 删旧种子 + 六页骨架裁剪规则 | 无 |
| 02 | [02-seed-embedding-and-write.md](./02-seed-embedding-and-write.md) | prototype_prompt 嵌入表与落盘改造（assets 直落 + 骨架落 _seeds） | 01 |
| 03 | [03-system-prompt-rewrite.md](./03-system-prompt-rewrite.md) | 系统提示词白名单纪律改写 + KICKOFF 更新 | 02 |
| 04 | [04-runner-and-register-check.md](./04-runner-and-register-check.md) | runner 装配点与登记搬运适配核对（预期近零改动） | 02 |
| 05 | [05-tests-update.md](./05-tests-update.md) | 两处测试断言更新 | 03、04 |
| 06 | [06-contract-and-docs-sync.md](./06-contract-and-docs-sync.md) | spec/agent-contract + ARCHITECTURE 同步 | 05 |
| 07 | [07-verify-and-acceptance.md](./07-verify-and-acceptance.md) | selfcheck + cargo test + 本地生成验收 | 06 |

## 依赖关系

```
01 → 02 → 03 → 05 → 06 → 07
         └→ 04 ─┘（04 与 03 可并行）
```

## 约定（继承 coding-rule / domain-extra-rule）

- 资产读写一律经 `WorkspaceFs`，禁止散落 `std::fs`（红线 §2）
- 编译期嵌入用 `include_bytes!`/`include_str!`，保持 worker 进程自包含，无新依赖、无构建步骤
- 旧种子文件物理删除，不留注释尸体（coding-rule §7）
- 注释中文，说明"为什么"；公开接口 `///` 文档注释
- spec 契约同步收口在步骤 06（代码落地后），避免契约先改代码未动的失真窗口
