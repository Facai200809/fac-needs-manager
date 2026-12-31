# 步骤 08：契约与文档同步 + 自检验收 + 部署注记

> 文件：`spec/agent-contract.md`、`ARCHITECTURE.md`、`.agents/pipeline.config.yaml`（如需）、部署文档
> 依赖：[步骤 07](./07-tests-update.md)

---

## 目标

行为契约与架构描述从 Tabler 体系切换到脚手架体系（与代码同批落地，不留契约-代码背离窗口）；全量自检通过；2-Cards 部署动作清单化。

---

## 契约同步（spec/agent-contract.md）

| 条目 | 旧表述 → 新表述 |
|------|----------------|
| prototype 模式工具集 | "workspace_files 单件" → "workspace_files + prototype_build 双件；prototype_build 无参数，构建报错经 error 结果回喂迭代，构建通过才准收口" |
| prototype run 流程 | "种子落盘（Tabler 资产直落 + 六骨架）" → "脚手架落位（scaffold_root → prototype_work，node_modules 缺失预飞 npm ci）+ registry 索引注入提示词" |
| prototype 收口 | "搬运登记 prototype_work/" → "worker 侧兜底 run_build → 通过才 register_prototype(prototype_work/dist)；构建失败 = run failed 收口（EV_RUN_FAILED）" |
| 输出形态 | "多文件纯 HTML" → "vite+React MPA 工程构建 dist（入口 dist/index.html，页面间相对 <a> 跳转）" |

（表格仅示意改动面，落地按契约文档现有行文格式改写对应行）

## 架构文档同步（ARCHITECTURE.md）

- agent 模块行：prototype 描述改"脚手架组装 + registry 索引注入 + prototype_build 构建回环（ADR-024）"
- worker 模块行：Prototype job 描述改"脚手架落位/依赖预飞/收口构建 → dist 登记（ADR-024）"
- 文件布局段：补 `scaffold/prototype/`（仓库根，脚手架模板）与 `src/agent/prototype_support.rs`、`src/worker/scaffold.rs`

## 规则/配置核对

- `.agents/rules/domain-extra-rule.md` §2 豁免注记已在步骤 02 落地——本步核对检测项：pipeline.config.yaml domain_checks 的 fs 检测对 `worker/scaffold.rs`（豁免点注释在文件头）与 `agent/prototype_support.rs`（无 std::fs/tokio::fs，仅 tokio::process）不误报；误报则同步调整检测配置并注明豁免依据
- 契约同步检查：跑 selfcheck 观察契约同步 WARN，语义冲突按 facai-contract 流程消化

## 验收清单

```bash
# 1. 全量测试（测试库铁律：只指 fnm_test）
FDE_TEST_DATABASE_URL="postgresql://$(whoami)@127.0.0.1:5432/fnm_test" cargo test
# 2. 自检
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

本地人肉验收（用户执行，前端验收不由 agent 启动浏览器——项目约定）：

1. 本地起 gateway/worker（fnm-up，关闭沙箱），选一个 sealed 基线触发"生成产品原型"
2. 过程抽屉可见：读索引 → blueprint → 逐页组装 → prototype_build 回环
3. 生成完成：原型页 iframe 预览 dist，页面间导航可点击、表单可交互、统计页有图表（bklit）
4. 构造一次失败路径验收：临时把 npm_path 配错 → 前端出现失败提示（不静默）

## 2-Cards 部署注记（下次上线执行）

1. 服务器装 Node ≥20（apt/nvm，非 Docker——环境红线），确认 npm 在 worker 运行用户 PATH 或配 [prototype].npm-path
2. `scaffold/prototype/` 随 rsync 同步到 /opt/fnm/scaffold/prototype/；服务器预跑一次 `npm ci` 暖 npm 缓存
3. `/opt/fnm/etc/config.toml` 追加 `[prototype]` 段（缺省可用，npm-path 视环境配置）
4. rustup release 重编译 + `systemctl restart fnm-gateway fnm-worker`（沿既有 fnm-deploy 流程）
5. worker 运行用户对 workspace/ 的写权限确认（npm ci 需在 workspace 内建 node_modules）
6. 原型 run 预算核对：max-turns 建议维持 ≥40（构建回环多耗轮次）、[agent].max-cost-cny 线上 30 不变

---

## 设计要点

1. **契约与代码同批**：Tabler → 脚手架的表述切换随本计划一次性完成，避免"代码已换、契约还在 Tabler"的背离窗口（facai-contract 会拦）
2. **部署注记进计划而非散落对话**：node 安装、脚手架同步、config 追加是下次上线的硬前置，清单化进 fnm-deploy 流程视野
