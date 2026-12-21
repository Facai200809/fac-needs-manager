# 步骤 05：全量验证收口

> 文件：无新增（执行验证）
> 依赖：步骤 01~04 全部完成

---

## 目标

编译、全量测试、自检三级通过，确认计划闭环。

---

## 核心定义

按序执行，任一失败回到对应步骤修复后重跑：

```bash
cargo check
cargo test
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

核对清单（selfcheck 之外的人工项）：

- [ ] `grep -rn "基线闭合仪式" src/` 归零——ADR-018 决策 7 被推翻的旧表述在代码注释中无残留
- [ ] `grep -rn "interview 模式整体跳过" src/` 仅剩 runner.rs 跳过分支一处且引用 ADR-020
- [ ] spec/agent-contract.md 的 interview_question 行与实现四态语义一致（facai-contract 语义核对）
- [ ] 全量测试含步骤 04 新用例全绿；无 ignore 用例新增

---

## 调用关系

```
cargo check → cargo test → selfcheck → 人工 grep/契约核对 → 完成（等待 /facai-coding 或人工验收）
```

---

## 设计要点

1. **验证顺序即修复定位顺序**：check 失败回步骤 01（类型/导入），test 失败回步骤 01/04，selfcheck 失败按报告指回对应规则文件。
2. **grep 归零项对应决策红线**：被推翻的旧理由必须物理清除（AGENTS.md 文档红线在代码注释上的延伸），防止后续维护者从旧注释复活旧语义。
