# 步骤 06：契约与架构文档同步

> 文件：`spec/agent-contract.md`、`ARCHITECTURE.md`
> 依赖：[步骤 05](./05-tests-update.md)（代码与测试落地后同步，消除"契约先改代码未动"失真窗口）

---

## 目标

行为契约与架构文档中 prototype 管线的种子表述从 design.css 体系切换到 Tabler 体系。

---

## 核心定义（改动点清单）

`spec/agent-contract.md` L37「prototype 管线装配」行：

```markdown
// 变更点（行内局部改写，整行结构不动）：
// ① "视觉基线由种子设计系统钉死（ADR-022）：种子含 design.css（shadcn 风格自包含
//    设计系统，零依赖零构建）与 sidebar shell 布局的 base/list/detail/form 四骨架；
//    视觉一律使用 design.css 组件类与 token、禁自造配色/圆角/阴影；输出契约追加
//    '复制 _seeds/design.css 至落笔目录…'"
// → "视觉基座由 Tabler 模板派生钉死（ADR-023）：Tabler 官方构建产物（css×3+js，
//    ~1.08MB，零外链零字体）由系统直落 prototype_work/assets/（模型零拷贝），
//    六页裁剪骨架（首页/列表/详情/表单/登录/空态+错误页，≤200 行/页）落 _seeds/
//    作为标记结构与类名白名单；模型严格沿用骨架结构与类名只改文案/数据/条目，
//    禁止自造类名组合与样式，页面以相对路径引用 assets/，禁外链与第三方库"
// ② "ADR-021/022" 引用 → "ADR-021/023"
```

`ARCHITECTURE.md` 两处：

```markdown
// agent 模块行："…产品原型输入装配与提示词（prototype_prompt，PRD 全文 + 索引 +
//   三步方法论 + 模板种子 include_str! 嵌入，ADR-021）"
// → "…（prototype_prompt，PRD 全文 + 索引 + 三步方法论 + Tabler 模板种子
//   include_bytes!/include_str! 嵌入，ADR-021/023）"
// worker 模块行："…Prototype job（batch=0 一次性 run → 收口搬运登记原型，ADR-021）"
// → 追加"（种子含 Tabler 资产直落 assets/，ADR-023）"表述
```

不改：`spec/` 其余条目（prototype 搬运登记/预览链路契约未变）；`.agents/rules/*`（domain 红线与本次无关）。

---

## 调用关系

纯文档动作；facai-selfcheck 的契约同步检查以本步骤产出为准。

---

## 设计要点

1. **同步时点在代码与测试落地之后**：契约必须描述已存在的行为，本步骤排在测试全绿之后执行
2. **ADR 引用口径统一**：仓库内所有涉及视觉基座的 ADR 指向收敛为 023（022 已物理删除，不允许悬空引用）
