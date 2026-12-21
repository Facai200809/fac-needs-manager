# 步骤 07：前端——三列看板、详情抽屉操作组、修改意见宏、跳转卡

> 文件：`frontend/src/types.ts`、`frontend/src/api.ts`、`frontend/src/pages/RequirementsPage.tsx`、`frontend/src/components/ProjectOverview.tsx`、`frontend/src/components/requirement-hint-card.tsx`（新建）
> 依赖：[06](./06-gateway-user-endpoints.md)（端点与 SSE 事件）

---

## 目标

看板五列改三列（待确认/已确认/已归档）+ 已废弃筛选；详情抽屉加操作按钮组（含置灰规则）；"修改意见"宏跳转对话预填提示词；新增"点击前往确认"跳转卡片（预留废弃/回退跳转位）。

---

## 模块结构

```
frontend/src/
├── types.ts                              ← RequirementOut +baselineId/originId；Status 联合类型收缩
├── api.ts                                ← confirm/rollback/retireRequirement + view=retired 参数
├── pages/RequirementsPage.tsx            ← 三列 + 已废弃 toggle + 抽屉操作组 + 宏
├── components/ProjectOverview.tsx        ← STATUS_COLUMNS 同步三列
└── components/requirement-hint-card.tsx  ← 新建：跳转提示卡
```

---

## 核心定义

```typescript
// ── types.ts ──
type RequirementStatus = 'drafted' | 'confirmed' | 'baselined'
interface RequirementOut {
  // ...现有字段...
  baselineId: number
  originId: number
}

// ── api.ts ──
confirmRequirement(pid: number, rid: number): Promise<RequirementOut>
rollbackRequirement(pid: number, rid: number): Promise<RequirementOut>
retireRequirement(pid: number, rid: number, rationale: string): Promise<RequirementOut>
listRequirements(pid: number, view?: 'active' | 'retired'): Promise<RequirementOut[]>

// ── RequirementsPage.tsx ──
const STATUS_COLUMNS = [
  { key: 'drafted', label: '待确认', dot: 'bg-info' },
  { key: 'confirmed', label: '已确认', dot: 'bg-success' },
  { key: 'baselined', label: '已归档', dot: 'bg-muted-foreground' },
]
// 视图切换：看板三列 ⇄ 已废弃列表（toggle，复用列容器；retired 卡片无操作组）

// 详情抽屉操作组（复用 artifact-preview-sheet 的 Sheet 模式）：
//   drafted   → [标记确认] [修改意见] [废弃]
//   confirmed → [回退待确认] [修改意见] [废弃]
//   baselined → 无操作组（仅查看，标注"已归档，不可变更"）
// 置灰规则：listBaselinesActive() 返回 204（无 open 基线）→ 全部动作置灰 + tooltip"需先开新变更周期"
// 废弃走 AlertDialog 二次确认 + rationale 文本框（必填，空禁用提交）

// 修改意见宏（不自动发送）：
//   点击 → 写入跨页传递 → 跳转 ChatPage → 预填输入框：
//   `请对需求条目 #${rid} 进行修改变更，修改意见如下：\n`
//   传递机制：sessionStorage key `pendingRequirementPrompt:{pid}`（ChatPage 挂载时读入输入框并清除）
//   —— 不经 URL query（长文本转义脏）不经全局 store（跨项目残留）

// ── requirement-hint-card.tsx（新建）──
interface RequirementHintCardProps {
  text: string                    // "条目《xxx》问卷答案已齐，建议确认"
  actionLabel: string             // "点击前往确认"
  onAction: () => void            // 跳转看板并打开对应条目抽屉
  // 预留位（本期不渲染逻辑，props 先收）：
  onRetire?: () => void           // "点击前往废弃"
  onRollback?: () => void         // "点击前往回退"
}
// 挂载点：ChatPage 对话流（Agent 提醒场景）+ RequirementsPage 空态引导
```

---

## 调用关系

```
RequirementsPage 抽屉 ──confirm/rollback/retire──► api.ts ──► gateway 端点
        │                                             │ SSE requirement_updated
修改意见宏 ──sessionStorage──► ChatPage 输入框 ──POST /chat──► Agent（requirement_write Modify）
requirement-hint-card ◄──SSE── 渲染"前往确认"引导 ──onAction──► 打开对应条目抽屉
```

---

## 设计要点

1. **baselined 行抽屉无操作组而非置灰组**：终态禁写是结构性事实，渲染一堆永远不可点的按钮是噪音；"已归档，不可变更"文案 + 无按钮即最诚实的呈现。
2. **宏用 sessionStorage 而非 URL/store**：意见文本是用户未完成的草稿，跨页一次性消费后即清除；URL 会进浏览器历史，全局 store 有跨项目残留风险。
3. **置灰数据源是 baselines/active 204**：前端已有该接口（ProjectOverview 在用），不新增"能否操作"查询接口——守卫真源在后端，前端只是提前渲染同一判定。
4. **提示卡预留 onRetire/onRollback**：本期"冲突跳转废弃/回退"不做（讨论稿 D6），但 props 形状先定，后续补逻辑不动组件签名——按用户要求为演进留位。
5. **组件复用优先**：Sheet/AlertDialog/卡片样式全部复用现有 coss 组件（artifact-preview-sheet、ConfirmDelete 的模式），不造新轮子。
