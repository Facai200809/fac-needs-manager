# 步骤 4：前端产物页签（手风琴 + 卡片列表）

> 文件：`frontend/src/components/artifacts-panel.tsx`、`frontend/src/pages/ChatPage.tsx`、`frontend/src/components/split-shell.tsx`
> 依赖：[步骤 3](./03-gateway-api.md)

---

## 目标

工作面板"产物"页签从占位变为完整列表：按产物类型手风琴折叠（Trigger 带图标+文字），卡片样式与图标参考 fac-ai-panel artifact-renderer。

> 复用优先：Accordion（`ui/accordion.tsx`）与 Tabs 既有件直接用；卡片新写但视觉规格抄 fac-ai-panel。

---

## 模块结构

```
frontend/src/components/artifacts-panel.tsx     [新]
frontend/src/pages/ChatPage.tsx                 [改] 数据获取 + SSE + 挂载
frontend/src/components/split-shell.tsx         [改] WorkPanel 增加 artifactsContent prop（对称 asksContent）
frontend/src/lib/api.ts（或既有请求层）          [改] artifacts 接口封装
```

---

## 核心定义

```tsx
// ── split-shell.tsx（最小改动，与 asksContent 同构）──────────────────
export interface SplitShellProps {
  asksContent?: ReactNode;
  artifactsContent?: ReactNode;   // [新] 产物页签内容；不传保留空态占位
  // …既有不变
}
// WorkPanel 渲染：value === "artifacts" && artifactsContent ? artifactsContent : 占位

// ── artifacts-panel.tsx ─────────────────────────────────────────────
export interface ArtifactItem {
  id: number;
  baselineId: number;
  baselineVersionNo: number;
  artifactType: string;
  typeLabel: string;
  fileName: string;
  relativePath: string;
  updatedAt: number;
}

/** 按类型分组 + 手风琴；Trigger = 类型图标 + typeLabel + 计数徽标 */
export function ArtifactsPanel({ items, onPreview }: {
  items: ArtifactItem[];
  onPreview: (item: ArtifactItem) => void;   // 步骤 5 接 Sheet
}): JSX.Element
// 结构：
// <Accordion type="multiple" defaultValue={全部类型}>
//   {groups.map(g => (
//     <AccordionItem value={g.type}>
//       <AccordionTrigger>  <TypeIcon /> {g.label} <Badge>{g.items.length}</Badge>  </AccordionTrigger>
//       <AccordionContent>{g.items.map(it => <ArtifactCard … onPreview />)}</AccordionContent>
//     </AccordionItem>
//   ))}
// </Accordion>

/** 产物卡片（视觉规格参考 fac-ai-panel artifact-renderer.tsx：图标/文件名/基线版本/时间）*/
function ArtifactCard({ item, onPreview }: { item: ArtifactItem; onPreview: () => void })
// 行内容：类型图标 | fileName | baseline{versionNo} 徽标 | 相对时间 | hover 显"预览"操作
// 点击整卡 → onPreview(item)

// 类型图标映射（单点维护）：srs→FileTextIcon, prd→FileCodeIcon,
// user_story→BookOpenIcon, use_case_set→ListChecksIcon, acceptance→BadgeCheckIcon（lucide，可按 fac-ai-panel 素材对齐）
```

```tsx
// ── ChatPage.tsx 挂载（仿问卷页签接入模式）──────────────────────────
// 状态：state.artifacts: ArtifactItem[]
// 首屏：GET /api/projects/{id}/artifacts
// 增量：SSE artifact_updated → action=registered 追加 / overwritten 就地更新
//       （与 questionnaire_updated 同一事件流分发处）
// 渲染：<SplitShell artifactsContent={<ArtifactsPanel items={state.artifacts} onPreview={…} />} />
```

---

## 调用关系

```
ChatPage ─ GET /artifacts ─────────► state.artifacts
SSE artifact_updated ──────────────► state.artifacts 增量
SplitShell(artifactsContent) ─► ArtifactsPanel ─► ArtifactCard ─ onPreview ─►（步骤 5 Sheet）
```

---

## 设计要点

1. **artifactsContent prop 对称扩展**：与 asksContent 同模式，SplitShell 不感知数据来源（保持 devl 自有化改造的框架纯净性）
2. **默认全展开**：产物类型有限（≤5 组），首屏即见全部；用户可手动折叠——比"默认折叠"更符合"打开就看到沉淀了什么"
3. **排序口径**：组内 updated_at 降序（最新更新在最上）；组间按类型枚举顺序固定（认知稳定，不跳动）
4. **空态文案**：沿用 PANEL_TABS 既有 hint（"Agent 产出的需求条目与文档产物会显示在这里"），零改动
