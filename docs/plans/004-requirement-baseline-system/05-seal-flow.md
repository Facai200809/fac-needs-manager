# 步骤 5：定稿确认链路（purpose 落库 → submit 识别 → seal）

> 文件：`src/worker/questionnaire.rs`、`src/gateway/api/questionnaire.rs`、`src/shared/events.rs`
> 依赖：[步骤 2](./02-baseline-domain.md)、[步骤 4](./04-agent-tools.md)

---

## 目标

打通"模型发起定稿确认卷 → 用户提交 → seal + 快照冻结"全链路，定稿权在人（ADR-011）。

---

## 模块结构

```
src/worker/questionnaire.rs        [改] ensure_rounds_on_suspend 落 purpose
src/gateway/api/questionnaire.rs   [改] submit_answers 识别 purpose=baseline_seal
src/shared/events.rs               [改] EV_BASELINE_SEALED 常量
```

---

## 核心定义

```rust
// ── worker/questionnaire.rs ──────────────────────────────────────────
// ensure_rounds_on_suspend 签名加参 purpose: RoundPurpose
// RoundActive { purpose: Set(purpose), … }   // 幂等键不变（run_id + tool_use_ids）

// ── shared/events.rs ────────────────────────────────────────────────
pub const EV_BASELINE_SEALED: &str = "baseline_sealed";
// payload: { baselineId, versionNo, sealedAt }

// ── gateway/api/questionnaire.rs（submit_answers 内，写完答卷事务后）──
// let round = …;
// if round.purpose == RoundPurpose::BaselineSeal {
//     // 定稿确认卷：仅按 round_id 定位基线（round.baseline_id 见设计要点 2）
//     baseline_domain::seal_baseline(db, project_id, round.baseline_id)
//         .map_err(|e| 409/400 语义化错误回问卷页签)  ；  // UnconfirmedItems → 409
//     notify_event(EV_BASELINE_SEALED, …)
//     // 启停联动沿用既有逻辑：waiting run → Resume（decisions 注入"用户已确认定稿"）
// }
```

---

## 调用关系

```
模型 ──ask_user(purpose=baseline_seal)──► 挂起
worker: ensure_rounds_on_suspend(purpose) → round(purpose=baseline_seal, baseline_id=active)
用户提交答卷（问卷页签）
gateway submit_answers ─┬► 答卷事务（items + round=submitted，既有逻辑）
                        ├► purpose==baseline_seal → baseline_domain::seal_baseline
                        │     └► 涉及条目 baselined + snapshot/diff 冻结
                        ├► notify_event(EV_BASELINE_SEALED) → SSE → 前端
                        └► 启停联动（waiting → Resume；否则延续 run，既有逻辑）
```

---

## 设计要点

1. **seal 只在 submit 侧触发**：模型侧无任何 seal 通道（ADR-011 定稿权在人）；即使模型反复出定稿确认卷，也必须用户逐卷提交才生效
2. **round 需携带 baseline_id**：出卷时模型可能不清楚基线 id，由 ensure_rounds_on_suspend 落 `active_baseline().id`（questionnaire_rounds 迁移时一并加列 `baseline_id BIGINT NULL`，仅 purpose=baseline_seal 的轮次填写）——seal 按此 id 执行，不解析答卷文本
3. **seal 失败（UnconfirmedItems）→ 409 回问卷页签**：答卷本身照常提交（用户的确认动作有效），但周期未定格，错误文案引导模型继续收敛条目或用户改期再确认
4. **seal 与启停联动同事务边界**：seal 属业务写入，与答卷事务的先后关系在编码时按"同事务或紧随其后的幂等补偿"取舍（domain-extra-rule §3 审核），计划不锁死实现姿势
5. **摘要投影不受影响**：定稿卷的结论照常走"问卷结论投影消息"入延续 run 上下文，模型在下一轮自然知道"已定稿"，无需特殊构造
