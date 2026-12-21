# 步骤 05：模板种子文件与 blueprint 输出契约

> 文件：`src/agent/templates/prototype/`（新，5 个文件）· `src/agent/prototype_prompt.rs`（注入点）
> 依赖：步骤 04

---

## 目标

预置模板种子（blueprint 模板 + 中性 HTML 骨架 + 三类页面骨架），编译期嵌入，run 启动时落盘 workspace，模型开工前 read 即得。

---

## 模块结构

```
src/agent/templates/prototype/
├── blueprint-template.md      blueprint 骨架：页面清单×需求条目覆盖矩阵 / 流程主线 / 迭代记录段
├── base.html                  中性 HTML 骨架：nav + main 容器 + 页间跳转链接约定 + 内联默认样式变量段
├── page-list.html             列表页骨架（表格/卡片列表 + 筛选区）
├── page-detail.html           详情页骨架（字段区 + 操作按钮区）
└── page-form.html             表单页骨架（分步表单 + 提交反馈）
（种子文件无逻辑，纯静态内容；编码阶段直接撰写，本计划不展开文件内容）

src/agent/prototype_prompt.rs  [改] run 启动时把种子落盘 workspace + 提示词声明路径
```

---

## 核心定义

```rust
// prototype_prompt.rs 追加
/// 种子文件静态嵌入（编译期，运行零 fs 依赖）
const SEED_BLUEPRINT: &str = include_str!("templates/prototype/blueprint-template.md");
const SEED_BASE_HTML: &str = include_str!("templates/prototype/base.html");
// ... 四个骨架同理，SEEDS: &[(&str, &str)] = &[("prototype_work/_seeds/blueprint-template.md", SEED_BLUEPRINT), ...]

/// run 启动前落盘种子到模型落笔目录下 _seeds/（幂等覆盖）；返回种子目录相对路径
pub async fn write_seeds(ws: &WorkspaceFs) -> anyhow::Result<String> { /* 占位 */ }
```

### blueprint 输出契约（提示词强约束，写入 blueprint-template.md）

```markdown
# 产品原型蓝图（baseline {version_no}）

## 迭代记录
- initial：{日期}，基于基线 #{version_no} 全量生成

## 页面清单 × 需求覆盖矩阵
| 页面 | 承载需求条目（id+标题） | 流程角色（主线/支线） | 关键交互 |
|------|------------------------|----------------------|----------|
| … | … | … | … |

## 流程主线
1. 入口页 → …（页面跳转 = 用户故事 as/想要/以便 叙事线）

## 未承载条目声明（必须显式列出，无则写"全覆盖"）
- （条目 id：原因）
```

---

## 调用关系

```
worker runner（步骤 06 run 启动前）
    └─ write_seeds(ws) ─→ workspace/{pid}/prototype_work/_seeds/*
    └─ 提示词含"先读 _seeds/ 全部文件再开工"指令
模型 ── workspace_files.read(_seeds/*) ──→ 按 blueprint 契约落盘页面
```

---

## 设计要点
1. 种子编译期 include_str!：部署零额外文件、worker 进程自包含（2-Cards rsync src 编译拓扑友好）
2. 落盘在 run 启动前由代码完成而非让模型手写骨架：确定性内容不花 LLM 轮次，模型轮次预算留给真正的生成
3. 迭代记录段 v1 只有一条 initial：将来对话迭代追加记录、增量改页面——占位达成（ADR-021 §3.8）
4. 覆盖矩阵是"叙事完整性"的机器可校验锚点：步骤 08 测试断言 blueprint 文件存在含矩阵表头；模型漏勾由提示词约束（矩阵缺口必须显式声明）兜底
