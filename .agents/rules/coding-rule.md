---
trigger: always_on
---

# fde-needs-manager 编码规则

> 本规则始终生效。编写或修改任何代码前，必须遵守以下全部指令。
> 架构背景详见 `ARCHITECTURE.md`；本文件是落地到代码层的可执行约束。
> 修改本文件后，同步更新 `.agents/pipeline.config.yaml` 中对应的检测项。

---

## 1. 依赖方向（红线）

合法依赖白名单（与 `pipeline.config.yaml` 的 `architecture.dependencies` 一致）：

```
agent   → shared
worker  → agent
worker  → shared
gateway → shared
```

- **shared 是依赖图底座**：shared 内禁止 `use crate::agent` / `use crate::gateway` / `use crate::worker`（FAIL 级检测）
- gateway 与 worker 是独立进程，**互不依赖**：通信只走 PG 队列（任务）与事件流（SSE），任何一方 import 对方都是红线
- gateway 禁止依赖 agent；agent 禁止依赖 gateway / worker
- 跨模块引用一律走 `use crate::<module>::...` 绝对路径

## 2. import 与模块可见性

- crate 内引用统一 `use crate::` 绝对路径；**禁止 `super::super::` 多级相对路径**
- 模块登记：子模块在 `mod.rs` 中 `pub mod xxx;` 声明；crate 根在 `lib.rs` 声明
- 可见性最小化：只 `pub` 真正对外的接口，内部实现一律私有；禁止为绕过依赖红线把东西无脑 `pub`
- **模块导入禁止副作用**：`mod`/`lib` 顶层不得执行 IO、连接建立或任何初始化逻辑，统一走显式 startup（bin 入口组装）

## 3. 错误处理与日志

- 错误一律 `?` 向上传播；应用层错误类型用 `anyhow`，需要被上层匹配的领域错误用 `thiserror` 定义
- 业务源码（`src/test/` 除外）禁止 `.unwrap()` / `.expect(` / `panic!` / `unreachable!` / `todo!`（FAIL 级检测）
  - Mutex 锁中毒用 `unwrap_or_else(|e| e.into_inner())` 处理，不 unwrap
- 日志统一 `tracing`，结构化字段（`tracing::info!(job_id = id, "已 claim")` 风格）；**禁止 `println!`**（测试目录除外）
- 日志不得包含敏感信息（LLM api-key、用户凭证）；api-key 落库前必须加密

## 4. 数据结构 / DTO

- sea-orm 实体放 `shared/models/`，对外 DTO 放 `shared/schema/`，**两者分离**：DB 实体不直接暴露给 API 响应
- DTO 序列化统一 `#[serde(rename_all = "camelCase")]`（前端 TS 消费）
- 需求状态机的流转只能经 shared 领域服务入口，禁止在任何模块散落 `UPDATE status`（见 domain-extra-rule）

## 5. 配置

- 配置统一在 `shared/config.rs` 定义加载结构体，从环境变量/配置文件读入；其他模块禁止直接 `std::env::var`（人工审核项）
- **配置三处同步**：新增配置项必须同时更新——① 加载结构体与默认值 ② `.env.example` / 部署文档 ③ `ARCHITECTURE.md`（涉及架构时）
- 复用现有变量来源优先，禁止新增零散环境变量导致配置碎片化

## 6. 注释与命名

- 命名：类型/ trait `PascalCase`，函数/变量 `snake_case`，常量 `UPPER_SNAKE_CASE`
- 公开接口写 `///` 文档注释；注释语言用中文，说明"为什么"而非复述代码
- 文件头部用 `//!` 模块注释说明职责与设计要点

## 7. 复用与代码组织

- **能复用的绝不重新造轮子**：优先复用项目已有代码和标准库；引入新依赖前先确认生态是否有成熟、维护活跃的库
- **从 fac-ai-rs（~/workspace/rust/fac-ai-rs）拷贝复用核心文件时**，保持与原文件的结构对应关系，便于后续比对同步；剥离 skills/MCP/memory 等无关钩子时删干净，不留注释尸体
- 严禁复制粘贴式屎山代码：大段可复用逻辑抽成函数或模块
- 函数与文件长度控制：不建议超长 fn 和超长单文件，但业务确有必要时允许保留——反对为了拆分而拆分
- 删除不再使用的代码时彻底删除，不留注释掉的和 rename 的尸体

## 8. 提交前自检

改动后运行自检确认无违规：

```bash
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

快速模式（跳过编译，仅静态检查）：

```bash
python .agents/skills/facai-selfcheck/scripts/selfcheck.py --fast
```
