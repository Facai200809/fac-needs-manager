# 步骤 06：契约同步与全量验收

> 文件：`spec/api-contract.md`、`.agents/rules/domain-extra-rule.md`（如有旁路表述）、全量验证命令
> 依赖：[步骤 01](./01-backend-remove-seal-job.md) [02](./02-audit-prompt-id-whitelist.md) [03](./03-interview-mode-seal-tools.md) [04](./04-frontend-interview-confirm-volume.md) [05](./05-frontend-seal-button-prefill.md)

---

## 目标

行为契约与领域规则与代码实态对齐；全量回归通过后交付。

---

## 契约同步清单

### spec/api-contract.md

```
删：/api/projects/{id}/baselines/seal 端点行（web seal 直触发）
删：事件表 seal_rejected 行
改：事件表 baseline_sealed / seal_blocked 描述——触发路径收敛为"模型 baseline_seal 工具"，
    删"web 端 Seal job 执行体（ADR-019）"表述
改：web 端挂载行——定稿入口描述改为"看板按钮预填对话指令"
核对：questionnaire_round 相关契约——interview 模式 ask_user 出卷落库是否需要补记
     （确认卷 purpose=baseline_seal 全模式统一，若契约按模式限定则更新）
```

### .agents/rules/domain-extra-rule.md

```
grep "Seal job / seal 端点 / web 直触发" 相关表述 → 更新为"定稿唯一收口 = 对话 run 调
baseline_seal 工具（ADR-019 决策 1 修订）"；baseline_seal 闭合单一收口点规则段落核对
```

### docs/android-api-guide.md

```
核对：seal 事件与安卓无关（baseline_sealed/seal_blocked 不进安卓 SSE 消费面）→ 预期零改动，
     仅确认无 "seal_rejected" 残留引用
```

---

## 全量验收

```bash
# 1. 后端编译 + 全量测试（fnm_test 库，严禁开发库）
FDE_TEST_DATABASE_URL=<fnm_test> cargo test

# 2. 前端构建
cd frontend && npm run build

# 3. 自检闭环
python3 .agents/skills/facai-selfcheck/scripts/selfcheck.py
#    FAIL = 0；WARN 逐条判定（误报说明理由 / 需修即修）

# 4. 新增/调整测试清单
#    删：src/test/worker/runner_seal.rs（整文件）、baseline_seal_flow.rs 两端点用例
#    增：interview 模式工具挂载断言 + seal 全链路用例（MockProvider 审计）
#    增：审计 prompt 白名单注入断言（prompt 文本含合法 ID 列表）
```

---

## 设计要点

1. **契约先行核对顺序**：先改 spec 再跑 selfcheck（selfcheck 的契约同步检查以 spec 为准）。
2. **测试库铁律**：跑带 FDE_TEST_DATABASE_URL 的测试前确认目标库为独立 fnm_test，严禁开发库。
3. 交付后由用户启动本地栈人肉验收前端（Agent 只改代码不启动浏览器验收）。
