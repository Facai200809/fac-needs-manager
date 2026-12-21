# 决策存档（ADR）

> 记录"为什么这么做"。实现细节归 `docs/plans/`，方案调研归 `docs/research/`。

| 编号 | 标题 | 状态 | 日期 | 一句话描述 |
|------|------|------|------|-----------|
| 001 | rust-runtime | Accepted | 2026-11-30 | 全 Rust 单 crate 后端，吞吐与内存密度优于 TS 且运维面小 |
| 002 | hitl-reuse-from-fac-ai-rs | Accepted | 2026-11-30 | HITL 中断恢复核心拷贝自 fac-ai-rs，剥离无关钩子 |
| 003 | pg-queue-trait | Accepted | 2026-11-30 | PG 队列 SKIP LOCKED + trait 抽象，写适配器即可切 MQ |
| 004 | requirement-state-machine-entry | Accepted | 2026-11-30 | 需求状态机三态（待确认/已确认/已归档）统一入口，确认权在人 |
| 005 | workspace-isolation | Accepted | 2026-11-30 | 文件读写限定 workspace/{project_id}，经 WorkspaceFs 助手 |
| 006 | parser-whitelist-over-sandbox | Accepted | 2026-11-30 | v1 无脚本沙箱，Agent 解析走固定解析器白名单 |
| 007 | event-channel-pg-notify | Accepted | 2026-11-30 | SSE 事件通道用 PG LISTEN/NOTIFY，历史回放走消息表 |
| 008 | frontend-react-vite | Accepted | 2026-12-01 | 前端 React+TS+Vite+coss，独立 dev server 代理 /api |
| 009 | questionnaire-standalone-storage | Accepted（部分被 010 取代） | 2026-12-03 | 问答独立存库为问卷双表，答卷独立接口，与消息解耦 |
| 010 | questionnaire-independent-lifecycle | Accepted | 2026-12-03 | 问卷独立生命周期不随 run 作废，经上下文注入与会话启停联动 |
| 011 | requirement-baseline-system | Accepted | 2026-12-04 | 基线=变更周期，条目挂基线周期物化复制，baselined 终态禁改 |
| 012 | artifact-owned-by-baseline | Accepted | 2026-12-07 | 产物归属基线，open 可覆盖 sealed 冻结，五类齐全才可闭合 |
| 013 | agent-requirement-toolset | Accepted | 2026-12-04 | 五工具接入基线体系，工具即守卫，定稿权在人 |
| 014 | elicitation-separation-of-duties | Accepted | 2026-12-08 | 提议/审计/采纳分权流水线，双拒绝窗口+定稿审计门禁 |
| 015 | completeness-audit-ritual | Accepted | 2026-12-08 | 审计常设化：引擎触发+七维证据规则+缺口登记表+提示词过程引导 |
| 016 | questionnaire-translation-pipeline | Accepted | 2026-12-09 | 问卷人话化：ask_user 边界收口翻译，免反译，双版本题面落库 |
| 017 | meeting-pipeline-android-api | Accepted | 2026-12-10 | 安卓接入：纪要前置管线实时驱动，问卷单条闭合，新输入联动消化 |
| 018 | interview-mode-pipeline | Accepted | 2026-12-11 | mobile 访谈模式：mode 装配+题卡状态表/闭合工具+条目溯源+两角色分工 |
| 019 | web-baseline-seal-and-card-reply | Accepted（同日修订） | 2026-12-14 | 定稿统一收口对话管线（废除 web 直触发），题卡 GET 单真源/回复通道 |
| 020 | interview-wrapup-audit-gate | Accepted | 2026-12-14 | interview 审计前置：wrap-up 出卡受完整性审计硬闸门，缺口客户在场时消化 |
| 021 | prototype-pipeline | Accepted（视觉基线定位被 022 取代） | 2026-12-15 | 产品原型管线：sealed 基线驱动 coding agent 生成纯 HTML 原型，基线一对一覆盖登记 |
| 022 | prototype-visual-baseline | Accepted | 2026-12-16 | 原型视觉基线：shadcn 风格设计系统种子 + sidebar shell 布局，品味外置不靠模型发挥 |

## 历史决策前身

- `docs/origin/讨论稿.md` —— 产品与架构头脑风暴原始记录及决议记录段（2026-11-30）
