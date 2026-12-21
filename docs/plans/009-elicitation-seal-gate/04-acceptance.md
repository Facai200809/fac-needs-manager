# 步骤 04：全量验收

> 依赖：[步骤 03](./03-contracts.md)

---

## 目标

编译、全量测试、静态自检、契约检查全绿；门禁与窗口②语义逐条核对 ADR-014 承诺。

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
| test/agent/baseline_tools.rs | baseline_seal 无审计拒绝出卷 / OpenGaps 拒绝且文本含缺口清单 / AllClosed 放行 |
| test/shared/baseline_domain.rs | seal AuditGate 兜底（种子缺审计 → 拒；补种子 → 过）；既有 seal 用例经 seed_all_closed_audit 适配 |
| test/gateway/baseline_seal_flow.rs | 定稿卷 AuditGate 409 文案 |
| test/gateway/audits_api.rs | 三接口正常路径 + 跨项目 404 + 空 note 400 + 幂等 close + close 后 gate 联动转 AllClosed |

### 3. 语义核对（对照 ADR-014 逐条确认，人工审核项）

- [ ] 窗口①零新机制：提案走 ask_user，无新增确认类模型工具（domain-extra-rule §5"确认权在人"红线不破）
- [ ] 窗口②驳回必须带 note；close 后 gate 正确放行/拦截
- [ ] 门禁双落点齐备：ask_user 发起侧 + seal_baseline 执行侧，任一单独被绕过仍有一道拦截
- [ ] seal 校验在事务内、先于既有闭合纪律/产物守卫
- [ ] spec 三件套与实现无冲突
- [ ] 依赖方向红线：audits.rs 在 gateway、工具守卫在 agent，无反向 import

### 4. 已知边界（验收时确认行为符合预期即可，不算缺陷）

- 前端审计卡/驳回 UI 未实现（前端计划另立），接口以测试验收
- 定稿 409 文案走既有问卷页签错误展示通道，无需前端感知新错误类型
