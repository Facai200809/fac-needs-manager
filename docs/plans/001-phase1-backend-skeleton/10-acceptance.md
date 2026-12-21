# 步骤 10：全链路验收

> 文件：无新源码；运行验证 + 修复回归
> 依赖：全部前置步骤

---

## 目标

证明第一阶段跑通：编译、自检、测试、HITL 全链路冒烟（无 LLM key 时用 mock provider）。

---

## 验收清单

```bash
# 1. 编译与静态检查
cargo check && cargo clippy -- -D warnings

# 2. 自检（依赖红线 / 领域规则 / 测试归口 / 契约同步）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py

# 3. 测试
cargo test
```

手工冒烟（mock provider，验证 HITL 闭环）：

1. `cargo run --bin gateway` + `cargo run --bin worker`（连本地 PG，迁移自动执行）
2. POST /api/projects 建项目 → POST chat 发"我要给客户做一个进销存"
3. Agent 触发 ask_user → SSE 收到 AgentSuspended，run 态 waiting
4. POST chat 回答问题 → Resume job → 续跑至 RunFinished
5. 杀掉 worker 后重启 → reclaim_stale 回收 + checkpoint 恢复，run 不丢不重
6. GET requirements 看板数据可取；GET baselines 结构可取

---

## 通过标准

- [ ] cargo check / clippy / test 全绿
- [ ] selfcheck 无 FAIL、无契约 WARN
- [ ] 冒烟 1~6 全部符合预期
- [ ] spec/ 三件套齐全且与实现一致
