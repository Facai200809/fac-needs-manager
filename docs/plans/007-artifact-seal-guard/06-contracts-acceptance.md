# 步骤 06：spec 契约同步 + 全量验收

> 文件：`spec/agent-contract.md` · `spec/api-contract.md` · `spec/database-contract.md`
> 依赖：[步骤 01–05](./README.md) 全部完成

---

## 目标

三件套契约反映产物闭合守卫与产物产出引导，与代码零漂移；跑全量验收闭环。

---

## 模块结构

```
spec/
├── agent-contract.md      [改] artifact_registry 行 + ask_user 答复 409 语义
├── api-contract.md        [改] 答卷 submit 行（409 缺产物文案）+ baseline_sealed 事件行（不变，核对）
└── database-contract.md   [改] seal 不变量段补产物齐全
```

---

## 核心定义

### spec/agent-contract.md

`artifact_registry` 行（L25）末尾追加：

```
；五类产物全部登记齐全是基线定稿前置条件（seal 事务内守卫，缺类 → MissingArtifacts），定稿确认前自查补缺
```

`ask_user 答复` 行或定稿卷相关描述处核对：答卷提交后 seal 可能因产物缺类 409（归 api-contract 详述，此处一句话带过即可）。

### spec/api-contract.md

答卷 submit 行（L57 附近）的 409 语义更新：

```
409 两种：① UnconfirmedItems（既有文案）② MissingArtifacts——缺产物类型清单（中文 label 顿号连接），
答卷本身照常提交（round=submitted、联动 Resume 已入队），基线保持 open，文案引导 Agent 继续产出登记
```

### spec/database-contract.md

seal 不变量段（L30-36 附近）追加一条：

```
- 产物闭合守卫（ADR-012 修订）：seal 事务内校验 open 基线登记行覆盖全部产物类型（5 类各 ≥1 行，
  scope = baseline_id 精确圈定，不继承上一周期），缺类 → MissingArtifacts 拒绝，事务回滚基线保持 open
```

---

## 调用关系

契约无调用关系，与代码的映射：

```
BaselineError::MissingArtifacts        ←→ database-contract seal 不变量
gateway 409 分支                       ←→ api-contract submit 行
SYSTEM_PROMPT 第 3 条 + 工具描述        ←→ agent-contract artifact_registry 行
```

---

## 设计要点

1. **契约三处同步点各司其职**：领域不变量归 database-contract、HTTP 语义归 api-contract、模型侧行为归 agent-contract——不跨文件重复长描述，交叉引用一句话
2. **验收顺序**：契约改完再跑自检（selfcheck 的契约同步检查会比对 spec 与代码）

## 验收（整计划收口）

```bash
cargo check                          # 编译通过
cargo test                           # 全部用例（含新守卫用例）通过，需 FDE_TEST_DATABASE_URL
cargo clippy -- -D warnings          # 零警告
python .agents/skills/facai-selfcheck/scripts/selfcheck.py   # 全 PASS
```

人工核对清单：

- [ ] seal 缺类拒绝、全齐放行、每周期重新登记三个语义均有测试钉住
- [ ] 定稿卷 409 文案含缺失产物中文名，答卷照常提交
- [ ] SYSTEM_PROMPT 含"信息充分即主动产出"与"五类齐全是闭合前提"
- [ ] artifact_registry 工具描述含闭合前提
- [ ] spec 三件套与代码语义一致，selfcheck 契约同步无 WARN
