# ADR-024：原型视觉基座——devl+coss 脚手架，vite+React 构建链路

- 状态：Accepted
- 日期：2026-12-31
- Supersedes: 023-prototype-tabler-visual-baseline（Tabler 模板派生，已物理删除）；同时取代 ADR-021 中「多文件纯 HTML 零构建」输出形态与「2-Cards 无 node」相关约束，ADR-021 其余决策（管线入口/输入装配/登记/预览/覆盖语义/迭代占位）全部不变
- 关联：ADR-021（原型管线本体）、ADR-008（前端主栈 vite+react+ts+tailwind v4+coss，本决策与主栈同体系）
- 调研来源：2026-12-31 对 devl.dev 与 coss.com/ui 的两路调研（对话存档）

## 背景与问题

1. Tabler 模板填空上线后实际产出观感用户不认可（"挺丑"）——静态 CSS 模板的视觉上限锁死产出，且图表能力缺失（ApexCharts 非 MIT 已剔除，"原型不出图表"是既定约束），驾驶舱/dashboard 场景无法承载
2. 用户钦点新基座：devl.dev（277 项 = 42 整页 screens + 37 blocks + 149 components，MIT）+ coss ui（Cal.com 设计系统，56 基础组件 + 529 particles，registry 拷入部分 MIT）——商业级成品观感，且与前端主栈（ADR-008）同体系，React+Tailwind 是模型高频训练语料
3. devl/coss 是 React 19 + Tailwind v4 组件源码体系（shadcn registry 模式，源码进项目），必须引入构建链路——ADR-021 的"多文件纯 HTML 零构建"形态与此根本不兼容，属架构级变更
4. token 经济约束：agent 直读全部组件源码不可接受；运行时联网查 MCP（devl MCP 需外联 devl.dev）与内网自包含工程收益（ADR-021/023 一路守住）冲突

## 决策

**原型产物从"多文件纯 HTML"切换为"vite+React+TS+Tailwind v4 工程构建后的 dist"：预建全预装脚手架，registry 源码与文档离线 vendor，目录索引常驻系统提示词，agent 经 workspace_files 按需读源码组装页面，构建报错经新增 build 回环工具迭代修复，dist 登记为产物、iframe 目录级预览。**

1. **脚手架（scaffold）一次建好**：coss init + devl 全量 screens/blocks/components 预装 + 依赖锁定 + 已知坑修复（脚手架默认字体 bug、Base UI 版本 pin 不一致）——每次生成整拷进项目 workspace，agent 落笔其中
2. **供给方式 = 离线 vendor + 索引点单**：registry 源码与文档 .md 全部 vendor 进仓（含自动生成的 index.json：名称/一句话用途/依赖清单），系统提示词只常驻目录索引，agent 按需读取具体源码——token 经济与 MCP get_item 等价（读多少取决于模型点多少，不取决于源码放哪），零 MCP 协议工程、零运行时外联；不接 devl MCP。两家的组装方法论从 SKILL.md/文档蒸馏进系统提示词（几百字常驻）
3. **组装纪律沿用"白名单"哲学**：新页面从最相近 screen/block 派生，只改内容/数据/条目数，禁止凭记忆脑补组件用法，需要新组件先读 registry 源码
4. **新增 agent 工具 prototype_build**：触发 tsc+vite 构建、返回编译报错、agent 迭代修复后再构建——构建验证闭环是 TSX 形态下的质量闸门（类型错误/导入错误不能开盲盒）
5. **产物与登记**：构建 dist 目录走既有登记搬运与 iframe 目录级预览（入口 dist/index.html）；「基线一对一覆盖」与 sealed 冻结例外不变
6. **管线其余全部不变**：sealed 基线唯一入口、PRD 全文 + 索引装配、blueprint 先行 + 覆盖矩阵、手动触发、无 HITL、budget_exhausted 语义
7. **部署面**：2-Cards 增设 Node 工具链（vite build）；脚手架预装依赖使生成时免 npm install，增量成本为纯 build 时长
8. **许可红线**：只从 shadcn registry/CLI 拷入代码（MIT），禁止从 coss 仓库非 registry 目录抄源码（AGPL-3.0）；devl 全量 MIT
9. **图表能力解禁**：devl screens 自带 bklit 图表（MIT），驾驶舱/dashboard 场景原生支持，此前"原型不出图表"约束随 Tabler 基座一并废止

### 备选方案对比

| 议题 | 选定 | 放弃方案与理由 |
|------|------|---------------|
| 视觉基座 | devl+coss 脚手架 | 继续养护 Tabler：实际观感不达预期且无图表能力；继续手写种子：022 已实证上限低 |
| 供给方式 | 离线 vendor + 索引点单 + workspace_files 按需读 | 接 devl MCP：Rust 运行时需重造 MCP 客户端（fac-ai-rs 迁移时已剥离）+ 生成时外联 devl.dev 破坏内网自包含；agent 直读全部源码：token 不可控 |
| 构建报错闭环 | prototype_build 工具回环迭代 | 构建失败即 fail：TSX 类型错误高发，开盲盒不可接受 |
| 产物形态 | vite+React 工程构建 dist | 维持纯 HTML：与 devl/coss 组件体系根本不兼容 |

## 理由

1. 视觉上限由 devl 商业级 screens 钉死（42 个整页模板覆盖 dashboard/设置/登录/邮件/日历等 9 类 SaaS 场景），用户直接钦点且可在官网预览未来观感，预期对齐成本为零
2. devl 组件即单文件 TSX + 显式依赖清单，typed props + 默认值，"模板填空"哲学在新体系下延续且更顺手——改内容/换数据即出页面
3. 离线 vendor + 索引点单在 token 上与 MCP 等价，省掉协议工程与运行时外联，内网自包含收益完整保留
4. 与前端主栈同体系（ADR-008），"原型→真实前端代码"的迁移路径首次打开；对话式迭代（ADR-021 预留）在结构化 React 组件上也比纯 HTML 可行得多
5. React+Tailwind+coss 是模型高频语料，且 devl/coss 文档原生面向 coding agent（每页 Markdown 版），理解负担趋零

## 正面后果

- 原型观感对齐 devl.dev 成品水准，视觉验收体验升级
- 图表（bklit，MIT）与驾驶舱场景原生支持，上轮讨论的"统计页图表化"需求随基座一并解决
- 加页面模板从"人工裁剪骨架"降级为"往脚手架放组件"，养护点更轻
- 原型与产品前端同栈，派生产物的复用想象空间打开

## 负面后果与缓解

- 架构级变更：2-Cards 加 Node、生成时长增加（纯 build，几十秒量级）→ 一次性部署动作 + 脚手架预装依赖免 install
- TSX 类型/导入错误风险 → prototype_build 回环工具迭代修复，构建通过才准登记
- coss registry 已知瑕疵（Base UI 版本 pin 不一致、默认字体 bug）→ 脚手架建好时一次修复并锁版
- AGPL 污染风险 → 红线钉死：只走 registry/CLI 拷入（MIT），供应商审计点唯一
- 277 项全量预装的构建体积 → vite tree-shake 未引用组件；实测超预算再裁剪预装清单
- 常驻上下文增加目录索引（几十行）→ blueprint 阶段零源码阅读，装配按点单读取，规模可控

## 修订记录

| 日期 | 变更 |
|------|------|
| 2026-12-31 | 初次建档。Tabler 实际观感不达预期，用户钦点 devl+coss；原型形态升级 vite+React 构建链路；供给方式定为"离线 vendor + 索引点单"；新增 prototype_build 构建回环；许可红线钉死 registry/CLI 拷入 |
