# 步骤 07：全量验收

> 依赖：[步骤 06](./06-contracts.md)

---

## 目标

编译、全量测试、静态自检、契约检查全绿；端到端语义逐条核对 ADR-015 承诺。

---

## 验收清单

### 1. 命令级

```bash
cargo check
cargo test
cargo clippy -- -D warnings
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

### 2. 测试覆盖核对（新增用例均落 src/test/ 对应归口）

| 归口 | 用例 |
|------|------|
| test/shared/audit_domain.rs | parse 五条证据规则、对账三态（新增/闭合/保持 asking）、gate 三态、digest 稳定 |
| test/worker/auditor_flow.rs | 独立调用落库、fence 容忍、解析重试、两次失败 Err、无基线 Skipped、closed gaps 注入含 close_note |
| test/worker/runner_audit.rs | Completed 跑审计+事件、审计失败 run 仍 completed、Suspended 不跑、digest 注入 |

（定稿门禁/audits 接口用例归 009 计划验收，不在本计划）

### 3. 语义核对（对照 ADR-015 逐条确认，人工审核项）

- [ ] 审计输入不含任何对话历史/消息内容（build_audit_prompt 的输入白名单源码核对）
- [ ] 提示词七维名与 AUDIT_DIMENSIONS 字面一致
- [ ] 审计失败不产生 run failed 事件、job 照常 complete
- [ ] 审计落库与 gap 对账同事务
- [ ] replaced 审计行保留不物理删除；gate/digest 只认 active
- [ ] spec 同步无冲突；database-contract 两新表 + 不变量为可判定陈述
- [ ] 依赖方向红线：audit_domain 在 shared、auditor 在 worker、无反向 import

### 4. 已知边界（验收时确认行为符合预期即可，不算缺陷）

- 审计者解析两次失败 → 本轮无审计记录 → 009 门禁落地后表现为定稿被拦（NoAudit），属设计内降级
- 本计划完成后定稿暂不受审计拦截（门禁在 009），审计已自动产出、缺口已跨轮积累
