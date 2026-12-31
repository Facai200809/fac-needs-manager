# 步骤 06：runner 装配与收口改造

> 文件：`src/worker/runner.rs`（run_prototype_job 分支）
> 依赖：[步骤 03](./03-worker-scaffold.md)、[步骤 04](./04-prototype-build-tool.md)、[步骤 05](./05-prompt-rewrite.md)

---

## 目标

run_prototype_job 六段流程重排：种子落位换脚手架落位 + node_modules 预飞，ToolContext 注入构建配置，收口新增 worker 侧最终构建，登记对象从 prototype_work/ 换 prototype_work/dist/。

---

## 核心定义

改造后的流程（伪代码，标注改动段）：

```rust
// 段 1~3（payload 解析 / fail-fast / 建 run）不动
//   注：collect_inputs 不动；instruction 分支桩不动

// 段 4 改：脚手架落位 + 依赖预飞（替代 write_assets/write_seeds）
let scaffold_root = deps.cfg.workspace_root_parent()  // 伪代码：cfg.prototype.scaffold_root 解析绝对路径
    .join(&deps.cfg.prototype.scaffold_root);
let copied = scaffold::install_scaffold(&ws, &scaffold_root).await?;   // 步骤 03
tracing::info!(project_id, baseline_id, copied, "脚手架落位完成");
scaffold::ensure_node_modules(&abs_work_dir, &deps.cfg.prototype).await?; // 缺失才 npm ci

// 段 5 改：装配（prompt 签名收窄 + 构建配置注入）
let engine = LoopEngine::new(provider, ToolRegistry::prototype(), Some(store.clone()))
    .with_db(deps.db.clone())
    .with_llm(Arc::clone(&deps.llm))
    .with_prototype_build(PrototypeBuildCfg {          // 步骤 04 注入位
        npm_path: deps.cfg.prototype.npm_path.clone(),
        build_timeout_secs: deps.cfg.prototype.build_timeout_secs,
    })
    .with_text_sink(notifier.sink())
    .with_tool_sink(notifier.tool_sink());
// system_prompt: build_prototype_system_prompt(&inputs)  ← 无 seeds_dir 参数

// 段 6 改：收口 = 最终构建 → dist 登记
LoopOutcome::Completed { text } => {
    // 收口 worker 侧兜底构建：agent 最后一次 build 后可能无改动即收口，
    // worker 再跑一次保证 dist 与源码一致（幂等，失败按 run failed 收口）
    match prototype_support::run_build(&abs_work_dir, &build_cfg).await {
        Err(build_err) => {
            // finish_run_by_id "failed" + queue.fail + EV_RUN_FAILED（build 报错尾部入事件）
            // —— 构建不通过绝不登记，TSX 质量闸门（ADR-024 决策 4）
        }
        Ok(_) => {
            // 登记：源目录从 PROTOTYPE_WORK_DIR 收窄为 dist 子目录
            let registered = artifact_domain::register_prototype(&deps.db, &ws,
                PrototypeRegisterInput {
                    source_dir_rel_path: format!("{PROTOTYPE_WORK_DIR}/dist"),
                    baseline_id,
                }).await;
            // Ok → finish_run_by_id "completed" + queue.complete + EV_RUN_FINISHED（原逻辑）
            // Err → 原 failed 收口逻辑
        }
    }
}
// Failed / BudgetExhausted 分支不动
```

abs_work_dir 推导（沿 WorkspaceFs 派生根哲学，不手拼越界路径）：

```rust
let abs_work_dir = deps.cfg.workspace_root
    .join(project_id.to_string())
    .join("prototype_work");   // npm ci / npm run build 的 cwd
```

---

## 调用关系

```
claim job → run_prototype_job
 ├ 段4  worker::scaffold::install_scaffold → WorkspaceFs 写 prototype_work/
 ├ 段4  worker::scaffold::ensure_node_modules → agent::prototype_support::npm_exec
 ├ 段5  LoopEngine::with_prototype_build → ToolContext.prototype_build
 ├ run  模型组装页面 → prototype_build 工具回环
 └ 段6  prototype_support::run_build（兜底） → register_prototype(dist) → finish_run
```

---

## 设计要点

1. **收口兜底构建必须存在**：不能信任"agent 说过 build 过"——模型可能谎报/最后一批改动后忘跑；worker 统一跑一次，dist 与源码一致性由系统保证，构建通过才准登记
2. **登记口径收窄到 dist**：产物目录只含构建产物（自包含、可预览），TSX 源码留在 workspace 供对话迭代（ADR-021 占位）复用，不进 artifacts
3. **build 失败 = run failed**：与 LLM 失败同收口通道（run_failed 事件 + queue.fail），前端既有失败提示链路零改动复用
4. **abs path 经 workspace_root 派生**：与 WorkspaceFs::open 同根推导，不引入第二个路径真相源
