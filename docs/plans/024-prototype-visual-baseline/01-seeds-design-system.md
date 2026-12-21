# 步骤 01：种子升级——design.css 设计系统 + sidebar shell 四骨架

> 文件：`src/agent/templates/prototype/`（design.css 新建；base/page-list/page-detail/page-form 重写）
> 依赖：无

---

## 目标

模型拿到的种子从"中性骨架"变成"成品级组件库"：一份自包含 design.css（shadcn 视觉语言手写移植）+ 四个引用它的 sidebar shell 布局骨架。好看是确定性的，不依赖模型发挥。

---

## 模块结构

```
src/agent/templates/prototype/
├── design.css        ← [新] 设计系统唯一载体（token + 组件类 + 布局类）
├── base.html         ← [改] shell 布局骨架（结构参考件，样式段删除，改 link 引入）
├── page-list.html    ← [改] 列表页骨架
├── page-detail.html  ← [改] 详情页骨架
├── page-form.html    ← [改] 表单页骨架
└── blueprint-template.md ← [零改动]
```

---

## 核心定义

### design.css 结构（CSS 语法伪代码，约 250–350 行）

```css
/* ===== 设计 token（shadcn 默认 zinc 主题移植，全部 :root 变量） ===== */
:root {
  --background / --foreground          /* 页面底/正文 */
  --muted / --muted-foreground         /* 次级底/次级文字 */
  --card / --card-foreground           /* 卡片底/卡片文字 */
  --primary / --primary-foreground     /* 主色（zinc-900 深底白字，非蓝）*/
  --secondary / --accent               /* 次操作/悬停底 */
  --destructive / --destructive-fg     /* 危险操作 */
  --border / --input / --ring          /* 边框/输入框描边/聚焦环 */
  --radius                             /* 圆角基准（0.5rem，派生 sm/md/lg） */
  --shadow-sm / --shadow-md            /* 阴影两级（卡片 hover 用） */
  --sidebar / --sidebar-foreground     /* 侧栏专属底/文字 */
}
```

```css
/* ===== 基础重置与排版 ===== */
*  box-sizing + margin/padding 归零
body  font-family system-ui 栈 + --background + --foreground + 14px 基准
h1/h2/h3  字重 600 层次（字号差异收敛，层次主要靠字重与灰度）
```

```css
/* ===== sidebar shell 布局类 ===== */
.shell        display:flex; min-height:100vh
.sidebar      固定宽 220px; --sidebar 底; 右边框; 内含 brand + 导航组
.sidebar a    导航项（默认 muted-foreground，hover accent，active 蓝字加粗标当前页）
.content      flex:1; 内边距 24-32px; max-width 1200px 居中
.page-header  页头行（标题 + 描述 + 右侧主操作按钮，space-between）
```

```css
/* ===== 组件类（模型只准用这些，禁止自造） ===== */
.card         白底 + --border + --radius-md + --shadow-sm（唯一悬浮层次来源）
.btn          按钮基类；.btn-primary / .btn-secondary / .btn-destructive / .btn-ghost 变体
.input / .select / .textarea   表单控件统一（--input 描边 + focus ring）
.badge        状态徽章；.badge-default/.badge-success/.badge-warning/.badge-destructive 四语义色
.table        表格：无竖线、行分隔 --border、表头 muted 底、行 hover accent 底
.field        表单字段组（label + 控件 + 描述文字间距纪律）
.feedback     提交反馈条；.feedback-ok / .feedback-error 语义变体
.empty        空态块（居中 muted 文案 + 边框虚线容器）
```

### 骨架约定（四个 html 骨架统一遵守）

```
<head> 仅 link design.css + meta，禁止 <style> 内联段（旧种子的整段内联样式物理删除）
<body> 结构 = <div class="shell"> <aside class="sidebar">brand + nav 链接</aside>
        <main class="content"> <div class="page-header">…</div> 页面主体 </main> </div>
导航   首页/列表/表单三链接 + 当前页 active 标注（各骨架不同）
内容   真实感示例数据纪律保留（禁 Lorem Ipsum）、HTML 注释承载条目 id 标注保留
脚本   page-form 保留最简提交反馈 JS；其余骨架零脚本
```

---

## 调用关系

```
design.css（种子）
   │  模型复制 _seeds/design.css → prototype_work/design.css（提示词钉死该步骤，见步骤 02）
   ▼
base/page-list/page-detail/page-form（种子骨架，<link href="design.css">）
   ▼
模型产出页面（prototype_work/）→ 登记搬运 → artifacts/prototype/baseline{n}/（预览相对引用天然成立）
```

---

## 设计要点

1. **样式从"逐页内联"改为"共享样式表"**：旧骨架每页内联复制样式段——设计系统膨胀到数百行后逐页内联会让模型抄写走样，各页不一致正是丑的来源；共享文件一次分发，各页天然一致，模型上下文反而更省
2. **主色用 zinc-900 深色而非蓝色**：shadcn 默认主题的"高级感"主要来自克制的中性色 + 深色主按钮，避免回到"默认蓝 admin 后台"观感
3. **组件类锁死而非 utility 类**：模型自由度收敛到"选组件 + 填内容 + 组布局"，写丑空间趋零（ADR-022 备选对比结论）
4. **design.css 必须随页面落笔目录分发**：预览是目录级静态服务，`<link href="design.css">` 相对引用要求该文件在 prototype_work/ 根——搬运指令由提示词钉死（步骤 02），本步骤只负责文件存在
5. **blueprint-template 零改动**：蓝图契约（覆盖矩阵/流程主线/迭代记录）与视觉无关，不掺和新变量
