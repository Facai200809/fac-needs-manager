# 步骤 09：契约核对与全量验收

> 文件：无新源码（核对与验证）
> 依赖：步骤 07、08

---

## 目标

代码 ↔ 契约一致性核对、selfcheck 全绿、构建与测试通过、用户手工验收。

---

## 契约核对清单（spec/ 已随 ADR-021 预更新，本步反向核对代码）

| 契约点 | 出处 | 核对内容 |
|--------|------|----------|
| agent_run_jobs.kind 增 prototype + payload | database-contract | JobKind 枚举、payload {baselineId, instruction} 与代码一致 |
| artifacts 第六类 + 路径/覆盖语义 | database-contract | 枚举值、artifacts/prototype/baseline{n}/index.html、唯一索引未动 |
| register_artifact 例外段 | database-contract 约定 | sealed 例外只存在于 register_prototype；五类守卫链未改 |
| 产物闭合守卫口径 | database-contract / domain-extra-rule §5 | 守卫恒 5 类，prototype 不参与 |
| POST /prototype / preview 端点 | api-contract | 校验链、错误码、MIME 行为一致 |
| prototype 管线装配 / registry | agent-contract | registry 单工具、输入装配、三步方法论、无 HITL、agent_delta 抑制 |

如发现偏差：以代码为准回改契约，或以契约为准修代码（最新决策语义优先），不允许双源漂移。

---

## 自动化验证

```bash
cargo check
cargo test                 # 全量回归，含步骤 08 新用例
npm run build              # frontend/
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

全部通过后按项目流程提交（分批 commit + 统一 push）。

---

## 手工验收清单（用户人肉执行，Agent 启动 gateway/worker/vite 后通知）

1. 选一个已有 sealed 基线的项目 → 产品原型页 → 该基线出现在版本下拉
2. 点「生成产品原型」→ 状态转"生成中"→ 完成后 iframe 出现可点击原型（index.html 入口）
3. 走通原型流程主线：导航可点击、表单可提交（前端反馈）、列表/详情/表单三类页面均有承载
4. 核对 blueprint（文档中心 artifacts 可见 prototype 行）：覆盖矩阵条目数 = 该基线 baselined 条目数
5. 同基线再次生成 → 预览刷新为新内容（覆盖生效），聊天流无任何原型消息/卡片
6. 切换到另一 sealed 基线 → 预览切换到对应原型（或空态）
7. 需求看板确认无污染：batch=0 消息不出现在对话页
8. 五类产物预览行为回归：文档中心既有产物预览不受影响

---

## 已知边界（验收时的预期行为，非缺陷）

- 生成质量依赖模型：覆盖矩阵缺口会显式出现在 blueprint「未承载条目声明」段，属方法论设计而非 bug
- 视觉为中性默认样式：ADR-021 明确不做视觉高保真
- instruction 迭代未实现：仅占位（payload 字段 + runner 桩 + blueprint 迭代记录段）
