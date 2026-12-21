# 步骤 2：问卷条目级闭合——领域服务 + 提交端点改造 + 轮次自动收口

> 文件：`src/shared/questionnaire_domain.rs`（新） · `src/shared/mod.rs` · `src/gateway/api/questionnaire.rs` · `src/shared/schema/api.rs`
> 依赖：[步骤 1](./01-foundation.md)（answer_source 列与实体字段）

---

## 目标

答卷提交从"整卷 all-or-nothing"改为"条目级闭合"：允许部分条目提交、禁止强制置 skipped、未提交条目保持 unanswered；全部条目终态时 round 自动 submitted 并触发对话联动（双桥梁语义不变）。闭合逻辑收敛为 shared 领域服务，gateway 与步骤 06 的 agent 工具共用。

---

## 模块结构

```
shared/questionnaire_domain.rs   ← 条目闭合 + 轮次自动收口（gateway / agent 工具唯一写入口）
gateway/api/questionnaire.rs     ← submit_answers 校验链改造（瘦身为校验 + 委托领域服务）
```

---

## 核心定义

```rust
// ── shared/questionnaire_domain.rs（新）──

/// 答案来源（ADR-017 决策 3：模型提取答案必须与用户答案可区分）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerSource { User, Meeting }

impl AnswerSource {
    pub fn as_str(&self) -> &'static str { /* "user" | "meeting" */ }
}

/// 单条闭合指令
#[derive(Debug, Clone)]
pub struct ItemClosure {
    pub question_key: String,
    /// None = 跳过（仅 User 来源允许；Meeting 来源必须给答案）
    pub answer: Option<String>,
    pub skip: bool,
    pub source: AnswerSource,
}

/// 闭合结果
#[derive(Debug)]
pub struct ClosureOutcome {
    /// 本次实际闭合条数（不含入参中已终态被拒的情况——被拒直接 Err）
    pub closed_count: usize,
    /// 闭合后轮次是否已全部条目终态并自动转 submitted
    pub round_closed: bool,
}

/// 条目闭合 + 轮次自动收口（单一事务）。
/// 校验链：round 存在且属于 project → status == collecting →
/// 每个 question_key 存在且当前 status == unanswered（终态条目拒绝闭合，
/// 错误信息附 key 清单）→ 逐条写 status/answer/display_answer/answer_source/
/// answered_at（skip 条目 answer=None、source=User）→
/// 全部条目 status ∈ {answered, skipped} 时 round=submitted + submitted_at。
/// 返回 outcome；轮次闭合时由调用方负责 NOTIFY（领域服务不做 NOTIFY，保持纯状态机）。
pub async fn close_items(
    db: &DatabaseConnection,
    project_id: i64,
    round_id: i64,
    closures: &[ItemClosure],
) -> anyhow::Result<ClosureOutcome> { /* ... */ }
```

```rust
// ── gateway/api/questionnaire.rs：submit_answers 改造 ──

// 校验链变化：
// ① answers 非空；question_key 无重复（保留）
// ② keys ⊆ 该轮 items 的 keys（多余仍 400，缺失不再要求——条目级语义核心变化）
// ③ 非 skip 答案非空白（保留）；④ 已终态条目出现于提交集 → 400（附 key 清单）
// ⑤ map_answer_to_original 人话→专业映射保留（ADR-016 决策 3，仅作用于本次提交集）
// ⑥ FOR UPDATE 复检 round collecting（保留，防 TOCTOU）
// ⑦ 构造 Vec<ItemClosure>（source=User，skip 条目 answer=None）→ 委托 close_items
// ⑧ outcome.round_closed == true → 走既有双桥梁联动（decisions 注入 / 延续 run，
//    decisions 构造口径不变：整轮全部条目——此刻全轮终态，覆盖完整性与旧整卷一致）
//    → 入队失败补偿：round 回退 collecting（既有逻辑保留）
// ⑨ outcome.round_closed == false → 只 NOTIFY（notify_questionnaire_round），不入队、不动 run
// 返回 SubmitAck { round_id, job_id（未联动时填 0）, job_kind, round_closed }
```

---

## 调用关系

```
安卓/前端 POST submit
  └► submit_answers（gateway 校验 + 映射）
       └► questionnaire_domain::close_items（shared，事务）
            ├► round 全终态？ ──是──► 双桥梁联动（Resume / 延续 run Start）
            │                    └► notify_questionnaire_round
            └────────否──────────► notify_questionnaire_round（仅通知）

agent 工具（步骤 06）
  └► questionnaire_domain::close_items（source=Meeting）
       └► round 闭合不联动（工具执行者就是当前 run 的模型）
```

---

## 设计要点

1. **条目终态不可覆盖**：一次闭合永久生效（错误清单提示）。旧整卷模式下重提交被轮次状态挡住，条目级模式下必须有同等防线，否则后到的提交会覆盖先到的答案（溯源被篡改）。
2. **decisions 注入口径无需放宽**：联动只在 round_closed 时触发，此刻整轮条目全终态，`build_decisions` 的全量覆盖天然成立——ADR-017 里"G6 防线削弱"的担忧被"整轮闭合才联动"的时机选择自然消解，G6 逻辑零改动。
3. **领域服务不做 NOTIFY**：闭合后是否联动、通知谁，是调用方（gateway 有联动、工具有"无联动"差异）的职责；领域服务只管状态机，保持可单测。
4. **入队失败补偿保持**：round 回退 collecting 的补偿逻辑保留（含 items 答案保留、前端可重提交语义）。
5. **前端零改动兼容**：前端整卷提交 = 一次提交全部 unanswered 条目，行为与旧版完全一致；新返回字段 roundClosed 为增量。
