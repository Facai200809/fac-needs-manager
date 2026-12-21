# 步骤 05：全量验证收口

> 依赖：步骤 01–04 全部完成

---

## 目标

编译/测试/自检全绿，旧表述全仓归零，种子视觉效果人工验收通过。

---

## 验证清单

```bash
cargo check
cargo test
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

1. **编译与测试**：三命令全绿（含 FDE_TEST_DATABASE_URL 指向 fnm_test 的 DB 用例——铁律：严禁指向开发库）
2. **旧表述清理归零**：grep 全仓 `低保真|中性默认样式|不做视觉|不追视觉` —— src/ 与 spec/ 零命中（decisions/021 的修订记录行与 docs/research 历史文档除外，属存档记录非活代码）
3. **种子人工验收**：将 `_seeds/` 四骨架 + design.css 临时复制到同目录（使相对引用生效），浏览器打开 base/page-list/page-detail/page-form 核对——sidebar shell 布局成立、组件类渲染正常、四页观感一致；验收后清掉临时副本（**前端好不好看由用户人肉验收，Agent 只准备环境并通知**）
4. **收口确认**：`git status` 核对改动面 = 本计划架构总览所列文件，无越界改动
