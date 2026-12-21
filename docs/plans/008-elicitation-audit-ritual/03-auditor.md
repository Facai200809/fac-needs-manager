# 步骤 03：worker 审计者 auditor

> 文件：`src/worker/auditor.rs`
> 依赖：[步骤 02](./02-audit-domain.md)（audit_domain）

---

## 目标

ADR-014 审计者的执行体：**独立上下文** LLM 调用（无对话历史，只读条目+溯源+清单）产出结构化七维审计，经 audit_domain 校验落库。独立性由"输入不含会话消息"结构性保证。

---

## 模块结构

```
src/worker/
├── auditor.rs          [增]
└── mod.rs              [改] pub mod auditor;
src/test/worker/
└── auditor_flow.rs     [增]
```

---

## 核心定义

```rust
/// 审计执行结果（调用方只关心这两态）
pub enum AuditOutcome {
    /// 已落库（audit_id）+ 门禁状态
    Recorded { audit_id: i64, gate: GateStatus },
    /// 无 open 基线（或条目为空）——跳过审计，不算失败
    Skipped { reason: String },
}

/// batch 收口审计入口（步骤 04 在 Completed 分支调用）
/// 失败语义：审计失败不 fail 主 run（见设计要点 4），只记日志 + 返回 Err 由调用方降级
pub async fn run_audit(
    deps: &WorkerDeps, project_id: i64,
    run_id: i64, batch: i32, turn: i32,
) -> anyhow::Result<AuditOutcome>;

/// 组装审计者输入（决定独立性的关键函数）：
/// 1. active 基线条目集：id / 标题 / 用户故事 / 验收标准 / 溯源 quote（requirement+requirement_source 两表 join）
/// 2. 已闭合缺口（含 close_note——用户"不做"依据必须可见，否则审计者会重判 blank）
/// 3. 七维清单 + 判定规则 + 输出 JSON 契约（维度 key 白名单 / closed 必须给 evidenceIds / gap 带建议提问）
/// 禁止：注入任何对话历史 / chat_messages / 问卷轮次内容
fn build_audit_prompt(entries: &[AuditEntry], closed_gaps: &[gap_item::Model]) -> String;

pub struct AuditEntry { pub id: i64, pub title: String, pub user_story: String,
                        pub acceptance: String, pub source_quotes: Vec<String> }

/// 解析审计输出：容忍 markdown fence，提取 JSON 对象 → parse_audit_json
/// 失败反馈重试一轮（把 parse 错误文本附回重问），仍失败返回 Err
async fn audit_with_retry(provider: &Arc<dyn LlmProvider>, prompt: &str) -> Result<(Vec<DimensionAudit>, String), anyhow::Error>;
```

LLM 调用复用 `LlmProvider::chat_stream`（空工具列表，累积 TextDelta 直到 End，忽略 ReasoningDelta），不新增 trait 方法；provider 经 `deps.llm.resolve(None, None)` 走项目默认模型（审计者不继承会话 LLM 选择——独立调用的模型可后续单独配置，本期共用默认）。

---

## 调用关系

```
步骤 04 runner（Completed 收口）
   └─► auditor::run_audit
         ├─► baseline_domain::active_baseline（定位 open 基线）
         ├─► requirements + requirement_source 查询（条目+溯源，经 shared 实体直查）
         ├─► audit_domain::close_gap 列表读取（closed gaps 注入输入）
         ├─► provider.chat_stream（独立调用，无历史）
         └─► audit_domain::record_audit（校验+落库+对账）
```

---

## 设计要点

1. **独立性 = 输入白名单**：`build_audit_prompt` 只接受条目/溯源/缺口三类输入，函数签名上就没有"历史"参数——比提示词层约束更硬
2. **closed gaps 必须注入**：用户说过"本期不做"的维度若不可见，审计者每轮都会重判 blank 并重新产出同一缺口，登记表永远清不掉
3. **失败不拖垮主收口**：解析两次失败 → run_audit 返回 Err，步骤 04 降级为 tracing::warn + 不产审计记录；后果是 gate 变 NoAudit 拦定稿（用户重新对话即再触发审计），而不是主对话报错——审计是旁路资产，不是主链路
4. **JSON 契约写进 prompt**：维度 key 用白名单列举、closed 必须给 evidenceIds（条目 id 数字）、每个 partial/blank 必须带 suggestion——把 parse_audit_json 的校验前置成生成约束，降低重试率
5. 成本核算：输入 = 条目级文本（数千 token）+ 一次重试上限，ADR-014 评估的分钱级
6. 测试：mock provider（复用 test/shared/llm_adapter 的桩模式）覆盖——正常落库、fence 容忍、解析失败重试后成功、两次失败返回 Err、无 open 基线 Skipped、closed gaps 注入文本包含 close_note
