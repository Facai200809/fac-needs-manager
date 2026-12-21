# 023：产品原型管线（ADR-021）

## 目标

sealed 基线一键生成多文件纯 HTML 产品原型（coding agent 一次性跑完），登记为第六类产物（与基线一对一覆盖），前端独立「产品原型」页预览。

验证命令：`cargo check` → `cargo test` → `npm run build`（frontend/）→ `python .agents/skills/facai-selfcheck/scripts/selfcheck.py`

## 架构总览

```
src/
├── shared/
│   ├── models/artifact.rs            [改] ArtifactType::Prototype 第六枚举
│   ├── models/agent_run_job.rs       [改] JobKind::Prototype
│   ├── artifact_domain.rs            [改] register_prototype（目录搬运变体 + sealed 例外 + 清目录覆盖）+ find_prototype
│   └── schema/api.rs                 [改] PrototypeGenerateIn/Out DTO
├── agent/
│   ├── tools/mod.rs                  [改] ToolRegistry::prototype()（workspace_files 单工具，无 HITL）
│   ├── prototype_prompt.rs           [新] 输入装配（PRD 全文 + 索引）+ 三步方法论系统提示词
│   └── templates/prototype/          [新] 模板种子（blueprint 模板 / HTML 骨架 / 列表·详情·表单页面骨架），include_str! 嵌入
├── gateway/
│   ├── api/prototype.rs              [新] POST /prototype（触发入队）+ GET /artifacts/{aid}/preview/{*path}（目录级静态预览）
│   └── mod.rs                        [改] 路由注册
├── worker/
│   └── runner.rs                     [改] JobKind::prototype 分支（独立 run + prototype 装配 + 完成收口登记 + 迭代分支桩）
└── test/                             [改] 各功能点测试（见步骤 08）
frontend/src/
├── components/AppLayout.tsx          [改] NAV_ITEMS 加「产品原型」
├── pages/PrototypePage.tsx           [新] 基线版本切换 + iframe 预览 + 生成按钮 + run 状态
├── lib/api.ts · types.ts             [改] prototype 接口与类型
└── App.tsx                           [改] 路由
```

## 步骤索引

| 步骤 | 文件 | 内容 | 依赖 |
|------|------|------|------|
| 01 | 01-artifact-prototype-domain.md | Prototype 枚举 + register_prototype 目录搬运变体 + sealed 例外 | 无 |
| 02 | 02-job-kind-payload.md | JobKind::Prototype + payload/DTO 定义 | 无（与 01 并行） |
| 03 | 03-gateway-prototype-api.md | 触发端点 + 目录级预览端点 + 路由注册 | 01, 02 |
| 04 | 04-agent-registry-and-prompt.md | prototype registry + 输入装配 + 三步方法论提示词 | 02 |
| 05 | 05-template-seeds.md | 模板种子文件与 blueprint 输出契约 | 04 |
| 06 | 06-runner-prototype-branch.md | worker prototype run 分支：装配 / 执行 / 收口登记 / 迭代桩 | 01, 02, 04 |
| 07 | 07-frontend-prototype-page.md | 导航加项 + 产品原型页（切换/预览/生成/状态） | 03, 06 |
| 08 | 08-tests.md | 各层测试 | 01–06 |
| 09 | 09-contract-and-acceptance.md | 契约一致性核对 + selfcheck + 全量验证 + 手工验收清单 | 07, 08 |

## 依赖关系图

```
01 ──┬────────── 03 ──────────────┐
02 ──┼── 04 ── 05 ┐               │
     │            ├── 06 ── 07 ───┼── 09
     └────────────┴──（01+02 并行；04 依赖 02）── 08 ┘
```

- 01 / 02 无依赖，可并行
- 03（gateway）与 04→05→06（agent/worker）两线并行，汇聚于 07（前端）与 08（测试）
- 09 收尾：契约核对 + selfcheck + 手工验收（前端验收由用户人肉完成）

## 关键语义速查（编码时不得偏离）

- 原型与基线**一对一**：基线版本即原型版本；同基线重复生成**覆盖**同一登记行与原型目录；唯一索引 (baseline_id, artifact_type) 不动
- sealed 冻结守卫**仅对 prototype 放行**，其余四类不变
- 原型目录：`artifacts/prototype/baseline{version_no}/`（ASCII type_dir）；登记 `relative_path` = 入口 index.html 完整相对路径
- 输入装配：**PRD 全文拼系统提示词，其余产物/条目只注索引**，详情模型用 workspace_files read 按需读
- prototype registry = workspace_files 单工具，**无 ask_user / 无 db 类工具**
- 模型自由落笔到 `prototype_work/`，**登记由 worker 收口搬运**（不是模型调工具）
- 迭代占位：payload `instruction` 恒 None；runner 分支桩 unreachable；blueprint 含迭代记录段
- run 语义：prototype run 用 **batch=0**（聊天 batch 从 1 起），聊天流不呈现其消息与卡片；runner 分支抑制 agent_delta NOTIFY，前端按 batch=0 过滤 run_status
- 模型用系统默认 LLM 配置；预算沿用 [agent].max-turns；配置零新增

## 约定（继承 coding-rule.md）

- 依赖方向：agent→shared、worker→agent/shared、gateway→shared；gateway 禁依 agent
- 绝对路径 `use crate::`；错误 thiserror（领域）/ anyhow（应用）；日志 tracing 禁 println
- DTO camelCase；雪花 ID 53 位；`.eq()` 绑 i64 列字面量写 `1i64`
- fs 只经 WorkspaceFs（预览端点与目录搬运同样走 WorkspaceFs 前缀校验逐文件读 bytes，不用 ServeDir）
- 配置零新增环境变量
- 前端组件优先复用项目已有组件（coss），按钮一律 coss 组件；前端验收由用户人肉完成
