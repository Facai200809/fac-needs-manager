# 步骤 06：worker prototype run 分支

> 文件：`src/worker/runner.rs`
> 依赖：步骤 01（register_prototype）、02（JobKind）、04（registry/装配）、05（种子）

---

## 目标

runner 新增 JobKind::prototype 分支：独立 run（batch=0）装配执行，完成后收口搬运登记原型；迭代分支桩占位。

---

## 模块结构

```
src/worker/runner.rs   [改] JobKind match 加 Prototype 分支 + run_prototype_job
```

---

## 核心定义

```rust
// JobKind match 主分派处新增（Summarize/Start 之间）：
JobKind::Prototype => {
    run_prototype_job(deps, &job).await?;
    return Ok(());   // 独立收口路径，不走通用 Start/Resume 尾部
}

/// 原型生成 job（ADR-021）：独立 run 语义（batch=0，聊天流不呈现）
async fn run_prototype_job(deps: &RunnerDeps, job: &JobModel) -> anyhow::Result<()> {
    // 1. 解析 payload：baselineId（必填，缺 → fail job）、instruction（v1 恒 None）
    //    迭代分支桩：if instruction.is_some() → unreachable 桩（fail job + "对话迭代未实现"），
    //    占位即分支已存在，将来实现替换桩体
    // 2. fail-fast 前置：collect_inputs（PRD 缺失等数据异常 → finish_run failed + run_failed NOTIFY + fail job）
    //    —— 在建 run 之前，避免异常 run 污染 batch=0 命名空间
    // 3. 建 run：RunStore::new(db, project_id, 0)（batch=0 专属系统管线 run；聊天 batch ≥ 1）
    //    → EV_RUN_STARTED（前端原型页按 batch=0 消费）
    // 4. write_seeds(ws)
    // 5. 装配：ToolRegistry::prototype() + build_prototype_system_prompt + LoopEngine
    //    流式回调中【不转发】agent_delta NOTIFY（原型输出静默运行，run_status 足够）
    //    LLM choice = None（系统默认模型）
    // 6. outcome 收口（复用既有 finish_run 语义）：
    //    Completed → 搬运登记：artifact_domain::register_prototype(prototype_work/, baseline_id)
    //                登记失败 → run failed + fail job（搬运失败不是可恢复态）
    //    BudgetExhausted / Failed / Suspended（结构上不可能，防御处理同 Failed）
    // 7. fail/complete job（queue trait）
    // 注意：不注入问卷摘要/审计 digest/历史折叠（与聊天 run 无关）；prototype run
    // 消息照常落 chat_messages（batch=0），checkpoint 机制原样生效（Resume 通道天然存在）
}
```

---

## 调用关系

```
queue claim ─→ runner 分派
                 └─ run_prototype_job
                      ├─ collect_inputs ──→ build_prototype_system_prompt
                      ├─ RunStore::new(batch=0) + LoopEngine（registry=prototype，无挂起）
                      ├─（完成）register_prototype ──→ artifacts 行 + EV_ARTIFACT_UPDATED
                      └─ finish_run + queue.complete/fail
前端原型页 ←── run_status(batch=0) / artifact_updated（SSE 既有事件）
聊天页   ←── 既有事件流（batch≥1 过滤不变，batch=0 事件由前端忽略）
```

---

## 设计要点

1. batch=0 专属系统管线 run：RunStore 以 (project_id, batch) 为键，聊天 batch 从 1 起，0 无冲突；checkpoint/消息表结构零改动，Resume 通道天然可用（迭代占位的地基）
2. 收口登记在 worker 不在模型：registry 无 db 工具，登记是确定性收口动作（模型落笔 → 代码搬运），与"登记不是模型权"的既有边界一致（ADR-013 哲学）
3. 抑制 agent_delta：原型输出流进聊天流是 ADR-021 明确排除的呈现（run 呈现在原型页）；agent_suspended 结构上不可能（无 ask_user）无需处理
4. fail-fast 在建 run 前：输入装配失败属数据异常（sealed 基线五类齐全由 seal 守卫保证），不产生 run 记录直接 fail job
5. JobKind match 的其他强制补齐点（编译器引导）：runner 分派、测试 enqueue helper、日志 kind 字段——逐处补 Prototype
