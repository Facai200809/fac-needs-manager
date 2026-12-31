# 步骤 07：测试全量更新

> 文件：`src/test/` 四处既有测试改造 + 新增两处
> 依赖：[步骤 06](./06-runner-rewire.md)

---

## 目标

测试断言从 Tabler 体系切换到脚手架体系；构建执行体与落位逻辑获得独立覆盖。测试规范沿 test-rule.md；DB 测试铁律不变（FDE_TEST_DATABASE_URL 指向 fnm_test）。

---

## 改造清单

### 1. `src/test/shared/prototype_prompt.rs`（重写断言）

```
- 删：Tabler 视觉基座硬约束断言（tabler.min.css 资产引用、骨架白名单措辞、assets 直落）
+ 增：prompt.contains("registry-index.json")         索引注入在场
+ 增：prompt.contains("src/pages/<page>/")           MPA 页面契约在场
+ 增：prompt.contains("prototype_build")             构建回环指令在场
+ 增：prompt.contains("bklit" 或 图表化措辞)          统计页图表引导在场（用户决议）
+ 增：prompt.contains("只读白名单" 或组件源码禁改措辞)  组装纪律在场
+ 增：PRD 全文 / 条目索引 / 产物索引段保留断言（原样保留）
+ 签名收窄确认：build_prototype_system_prompt(&inputs) 无 seeds_dir 参数
```

### 2. `src/test/worker/prototype_run.rs`（端到端重定向）

```
- 删：Tabler 种子落盘断言（prototype_work/assets、_seeds/ 六骨架）
+ 增：脚手架 fixture（tempdir 造 mini 脚手架：package.json + src/pages/index/ + 假 registry-index.json）
     cfg.prototype.scaffold_root 指向 fixture
+ 增：install_scaffold 落位断言（prototype_work/ 内容与 fixture 一致、排除项不出现）
+ 增：收口构建由假 npm 承接（cfg.prototype.npm_path 注入 shell 假脚本：touch dist/index.html）
+ 增：登记行 relative_path 指向 dist 产物路径；构建失败路径 → run failed + EV_RUN_FAILED
```

### 3. `src/test/shared/artifact_prototype.rs`（登记口径）

```
- 删：源目录 = prototype_work 整目录的登记断言
+ 增：source_dir = prototype_work/dist 时，登记搬运只含 dist 子树、入口 index.html 可预览
+ 增：dist 缺 index.html → 登记失败路径（沿用既有失败断言形态）
```

### 4. `src/test/gateway/prototype_api.rs`（最小触碰）

```
保持：触发校验链（404/400 no_sealed_baseline/invalid_baseline/202）全部不动
核对：payload 序列化断言无 templateId 等新字段（范围外确认）
```

### 新增 1. `src/test/agent/prototype_build_tool.rs`

```
+ 假 npm 脚本（exit 0 + stdout 尾部）注入 → ToolResult::ok 含"构建成功"
+ 假 npm 脚本（exit 1 + 长报错）→ ToolResult::error 且报错尾部 ≤6000 字符截断生效
+ cfg 未注入（None）→ error 结果含"未注入"可行动提示（沿 db 类工具断言惯例）
```

### 新增 2. `src/test/worker/scaffold.rs`

```
+ install_scaffold：fixture 拷贝计数、排除项（node_modules/dist/.git）不落 workspace、
  幂等（二次落位先清后写，旧残留文件消失）
+ ensure_node_modules：node_modules 在场跳过（不触发子进程）；缺失时假 npm ci 被调用
```

---

## 验证命令

```bash
FDE_TEST_DATABASE_URL="postgresql://$(whoami)@127.0.0.1:5432/fnm_test" cargo test
```

---

## 设计要点

1. **假 npm 是构建链路可测性的根**：npm_path 配置化（步骤 02）天然提供测试注入口——CI/本地无 node 依赖也能全量跑测试
2. **端到端 fixture 用 mini 脚手架**：真实脚手架 300+ 文件不进测试；fixture 只需验证"拷贝/排除/构建/登记"四段机制，组件正确性由步骤 01 的人肉构建验收承担
3. **失败路径全覆盖**：构建失败收口（run failed）与登记失败（dist 缺入口）是新增的失败通道，必须各有断言——这是预算耗尽提示卡事故的教训（失败不可静默）
