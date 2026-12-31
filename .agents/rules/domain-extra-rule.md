---
trigger: always_on
---

# fde-needs-manager 领域专用规则

> 本文件记录特定业务领域的架构红线——通用编码规则（`coding-rule.md`）无法覆盖的领域约束。
> 其中可静态检测的条目已同步到 `pipeline.config.yaml` 的 `domain_checks` 段。

## 规则清单

### 1. 队列操作必须走 queue trait（红线）

**规则描述**：队列的入队/claim/complete/fail 只能经 shared 定义的 queue trait 及其 PG 适配器调用；业务代码禁止直写队列 SQL（`FOR UPDATE SKIP LOCKED` 等语句只能出现在队列适配器实现内）。

**理由**：这是后期平滑切 MQ 的前提——切队列时只需新写一个 trait 适配器，业务代码零改动。

**检测方式**：静态检测（gateway/agent 模块出现队列 SQL 即 FAIL，见 config `domain_checks`）；worker 内的队列适配器实现文件是唯一豁免点，worker 内其他文件出现队列 SQL 由人工审核把关。

### 2. 文件读写必须限定 workspace/{project_id}（红线）

**规则描述**：所有文件读写必须经 shared 的 WorkspaceFs 助手（构造时绑定项目工作空间根，内部做路径前缀校验，防目录穿越）；agent / gateway / worker 模块禁止散落 `std::fs::` / `tokio::fs::` 直接调用。

**理由**：多项目文件隔离与安全。`workspace/{project_id}` 是服务器侧实现细节，越界读写会破坏项目间隔离。

**检测方式**：静态检测（agent/gateway FAIL、worker WARN，见 config `domain_checks`）；WorkspaceFs 自身在 shared 内实现，不在检测范围。

### 3. checkpoint 必须与业务写入同事务（红线）

**规则描述**：agent run 的 checkpoint（消息、审计、状态、挂起调用清单）落库必须与同轮业务写入在同一事务内提交；禁止旁路写 checkpoint 或先写业务后补 checkpoint。

**理由**：HITL 状态一致性的根。checkpoint 与业务状态不一致会导致恢复续跑后重复执行或丢失已确认决策，且崩溃恢复无法弥补。

**检测方式**：人工审核（事务语义无法 grep）；facai-review 审核涉及 store/checkpoint 的变更时必须逐条核对事务边界。

### 4. 需求状态机流转必须走统一入口（红线）

**规则描述**：需求条目状态（`drafted → confirmed → baselined`，baselined 为终态；confirmed→drafted 变更重开跳版本）的流转只能经 shared 领域服务的统一入口函数（内含合法流转校验）；任何模块禁止用裸 SQL / `Expr::value("...")` 旁路写状态值。

**理由**：状态机非法流转（如 drafted 直跳 baselined）会破坏需求管理方法论闭环和版本快照的正确性。

**检测方式**：静态检测（gateway/agent 出现状态字面量旁路即 FAIL，见 config `domain_checks`）；shared 领域服务自身是唯一豁免点。

### 5. 已归档条目终态禁写 + 闭合硬纪律 + 确认权在人（红线）

**规则描述**：
- **baselined 行终态禁写**：已归档条目禁止任何 UPDATE（modify / retire / 重开均非法）；变更一律经新开基线的周期物化副本承载（ADR-011 copy-on-open），物化复制必须与 baseline_create 同事务
- **闭合硬纪律**：open 基线存在未闭合（drafted）条目时禁止 seal，永不放行；闭合判据 = confirmed | retired，范围 = open 基线条目集
- **产物闭合守卫**：open 基线未在本周期登记齐全部产物类型（每类至少一条登记行）时禁止 seal，永不放行；每个周期必须重新登记全部产物类型，禁止继承上一周期登记充当本周期产物（ADR-012）；守卫口径恒为 5 类（srs/prd/user_story/use_case_set/acceptance），prototype 不纳入（它是 sealed 后的派生产物，ADR-021）
- **sealed 冻结例外唯一口**：产物 sealed 冻结（ADR-012）仅对 prototype 类型放行——允许 sealed 基线登记/覆盖原型目录（artifacts/prototype/baseline{n}/，目录搬运 + 覆盖先清子目录）；其余四类 sealed 后登记/覆盖一律拒绝，禁止扩大例外范围（ADR-021）
- **确认权在人**：确认 / 回退 / 废弃只存在用户端点通道，禁止新增任何确认/废弃类模型工具（与 seal 同构，防止 seal 判据被模型自行满足）

**理由**：已归档行的物理冻结是 sealed 快照审计刚性的结构保证；确认权若开放给模型，"全部闭合"会被模型自行满足，定稿权被架空。

**检测方式**：终态禁写、seal 校验（条目闭合 + 产物齐全）、确认通道属事务/接口语义，grep 不可覆盖——人工审核把关，facai-review 审核涉及 requirement/baseline/artifact 写路径的变更时逐条核对；状态字面量旁路沿用 §4 静态检测。

---

## 补充指引

- **原型构建链路豁免（ADR-024）**：
  ① `worker/scaffold.rs` 读 `scaffold_root` 属系统资产装配（脚手架体积数 MB，不宜
  include_bytes 嵌入），是 §2 的登记豁免点，与队列适配器的 SQL 豁免同性质；
  ② npm/vite 构建子进程在项目 workspace 内写文件（node_modules/dist），属固定命令副作用、
  cwd 钉死项目目录，不经 WorkspaceFs；agent 侧仅允许经 `agent/prototype_support.rs`
  的受控执行体发起，禁止模型传参
- 新增领域红线时，在本文件追加章节
- 若新红线可静态检测（grep 能覆盖），同步在 `pipeline.config.yaml` 的 `domain_checks` 段追加检测项
- 若新红线涉及行为契约变更，同步调用 `/facai-contract` 更新 `spec/`
