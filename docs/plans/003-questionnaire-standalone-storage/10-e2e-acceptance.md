# 步骤 10：E2E 验收 + 自检

> 文件：`src/test/`（新增测试归口）、`spec/`（契约同步）
> 依赖：全部步骤

---

## 目标

全链路验证问卷机制闭环，确认 G1–G6 全部达成，selfcheck 通过，spec/ 契约同步。

---

## 模块结构

```
src/test/
├── shared/questionnaire_models.rs   [新增] 实体/迁移冒烟
├── worker/questionnaire_writer.rs   [新增] 出卷幂等/取代/作废/时序（complete 前出卷）
├── worker/questionnaire_resume.rs   [新增] HITL 四路径（test-rule §3）
├── gateway/questionnaire_api.rs     [新增] 校验链/事务/fail-fast/二次核对
└── mod.rs                           [修改] 登记
```

---

## 核心验证清单

### P1 验收（步骤 01–05 后）

1. Agent ask_user 挂起 → `questionnaire_rounds` 有 collecting 轮、`questionnaire_items` 全 unanswered、`tool_use_ids` 正确
2. 同 run Agent 二次 ask_user → 旧轮 superseded、新轮 collecting（幂等：重放 job 不重复出卷）
3. run completed/failed → 未提交轮 invalidated，数据保留
4. `GET /questionnaires` 返回轮次+items+progress；SSE 收到 `questionnaire_updated`
5. 普通聊天（无问卷）链路回归不受影响

### P2 验收（步骤 06/07 后，**步骤 08 的门禁**）

6. 缺题提交 → 400 且报缺失 key 清单；多余 key → 400
7. 答满提交 → 202，items 落答案、round=submitted、Resume 入队、SSE 收到 submitted 事件
8. **G6 核心**：Resume 后断言 LLM 收到的 tool_result 含全部答案（含 skip 题的"（用户跳过）"）；decisions 为空场景（run 已不在 waiting）→ 400/409，答案不落
9. 重复提交 → 409；入队失败模拟 → 轮次回退 collecting 可重试
10. 聊天消息表确认零新行（答卷路径）
11. Q3：答完一轮后发起新 Start → system prompt 含历史问卷摘要；无历史问卷时不注入
11a. **崩溃重启恢复路径（test-rule §3，HITL 四路径之一）**：
    - 挂起出卷后 worker 崩溃（complete 前）→ 重启 job 重试 → 幂等重出卷不重复
    - 答卷提交后、Resume 执行前 worker 崩溃 → 重启续跑 → tool_result 答案完整（零丢失）
    - waiting run 无 collecting 轮的异常态 → list 接口告警可观测

### P3 + 最终（步骤 08/09 后）

12. 旧 answers 路径移除后：waiting 时纯文本回复仍可（text 通道）、新 Start 正常
13. 前端：问卷页签渲染、提交拉起、占位条、409/400 提示、旧 answer 块只读折叠
14. 需求详情 clarifications 段显示问卷聚合数据

### 自检与契约

```bash
cargo check && cargo clippy -- -D warnings && cargo test
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
# 契约变更（api-contract：chat 判定/新端点/SSE 事件；database-contract：新表/clarifications 冻结）
# → /facai-contract 同步 spec/，消除 selfcheck WARN
```

---

## 设计要点

1. **测试归口 src/test/**（coding-rule/test-rule）：按功能点拆文件，与现有 src/test/{shared,worker,gateway} 结构对齐。
2. **验收分三段对应三步切分**：P2 的第 8 条是步骤 08 的执行门禁——未通过不删旧路径（G6）。
3. **tool_result 断言方式**：Resume 后查 checkpoint 恢复消息或从 run 完成后的对话行为验证；测试可用 mock provider 断言请求体中 tool_result 内容。
4. **零丢失负例必须覆盖**：第 8 条的 fail-fast 场景（decisions 为空拒绝受理）与第 9 条的补偿回退是 G6 的直接验证点；worker 二次核对（decisions 不覆盖全部挂起调用 → run failed + NOTIFY）同样入自动化清单（gateway/questionnaire_api.rs 或 worker/questionnaire_resume.rs）。
5. **崩溃恢复用例**：模拟方式对齐现有 HITL 测试基建（job 重试路径 + load_checkpoint 恢复），不做真实进程 kill。
