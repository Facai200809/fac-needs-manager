# 步骤 5：SideSheet 预览移植 + 对话内产物提示卡

> 文件：`frontend/src/components/artifact-preview-sheet.tsx`、`frontend/src/components/ArtifactHintCard.tsx`、`frontend/src/pages/ChatPage.tsx`
> 依赖：[步骤 4](./04-frontend-panel.md)

---

## 目标

点击产物卡 → SideSheet 抽屉（80% 页宽）渲染预览（渲染方案移植 fac-ai-panel f-artifact-preview）；对话流内产物登记后展示提示卡（同问卷占位条形态）。

> 复用优先：Sheet 容器用 `ui/sheet.tsx`；预览内核从 `/Users/worker/Workspace/web/fac-ai-panel/src/components/f-artifact-preview/`（index.tsx / JitPreviewViewer.tsx / PptxPreviewViewer.tsx / xlsx-drawing-sanitize.ts）移植，按本项目依赖做裁剪。

---

## 模块结构

```
frontend/src/components/artifact-preview-sheet.tsx   [新]
frontend/src/components/ArtifactHintCard.tsx         [新]
frontend/src/pages/ChatPage.tsx                      [改] Sheet 状态 + 提示卡挂载
frontend/package.json                                [改] 预览所需依赖（按移植实裁）
```

---

## 核心定义

```tsx
// ── artifact-preview-sheet.tsx ──────────────────────────────────────
/** SideSheet 产物预览：80% 页宽抽屉；渲染分发按扩展名 */
export function ArtifactPreviewSheet({ item, open, onOpenChange }: {
  item: ArtifactItem | null;
  open: boolean;
  onOpenChange: (v: boolean) => void;
}): JSX.Element
// 结构：
// <Sheet open onOpenChange>
//   <SheetContent side="right" className="w-[80vw] max-w-none sm:max-w-[80vw] p-0 flex flex-col">
//     <header>{类型图标} {item.fileName} · baseline{item.versionNo} · 类型徽标</header>
//     <div className="flex-1 overflow-auto">
//       <ArtifactViewer path={`/api/projects/{pid}/artifacts/${item.id}/file`} ext={extOf(item)} />
//     </div>
//   </SheetContent>
// </Sheet>

/** 渲染分发（移植自 f-artifact-preview/index.tsx，裁掉本项目用不到的类型）*/
function ArtifactViewer({ path, ext }: { path: string; ext: string }): JSX.Element
// md / txt  → Markdown 渲染（复用 frontend/src/components/markdown.tsx + fetch 文本）
// docx/pdf  → fac-ai-panel 对应 Viewer 移植（docx 预览 / pdf iframe 或 pdfjs，按原实现）
// xlsx/csv  → 表格预览（移植时保留 xlsx-drawing-sanitize 清洗逻辑）
// pptx      → PptxPreviewViewer 移植
// 其他      → "暂不支持预览，可下载查看" 兜底（下载链 = 同一 file 接口）
```

```tsx
// ── ArtifactHintCard.tsx（同问卷占位条形态，见 ChatPage 既有占位条）──
/** 产物提示卡：SSE artifact_updated(action=registered) 驱动，点击 → 打开预览 Sheet */
export function ArtifactHintCard({ item, onOpen }: { item: ArtifactItem; onOpen: () => void }): JSX.Element
// 文案："Agent 已沉淀{typeLabel}《{fileName}》· baseline{versionNo}　[点此查看]"
// 交互：整条可点 → onOpen(item)；同产物覆盖更新不重复出卡（action=overwritten 静默）
```

```tsx
// ── ChatPage.tsx ────────────────────────────────────────────────────
// 状态：const [previewItem, setPreviewItem] = useState<ArtifactItem | null>(null)
// 分发：SSE artifact_updated && action==="registered" → setHintItem(item)（提示条展示）
// 挂载：消息流占位条区域渲染 <ArtifactHintCard item={hintItem} onOpen={it => setPreviewItem(it)} />
//       <ArtifactPreviewSheet item={previewItem} open={!!previewItem} onOpenChange={…} />
// 卡片 onPreview → setPreviewItem（步骤 4 接口闭合）
```

---

## 调用关系

```
ArtifactCard ─onPreview─► ChatPage.setPreviewItem ─► ArtifactPreviewSheet
                                                        └ ArtifactViewer ─ GET /artifacts/{id}/file
SSE artifact_updated(registered) ─► ArtifactHintCard ─点击─► setPreviewItem
```

---

## 设计要点

1. **Sheet 80vw 而非 80% 容器宽**：抽屉覆盖整页（含左侧栏）才有"沉浸预览"感；`max-w-none` 抵消 Sheet 默认 sm:max-w 约束
2. **移植而非重写**：f-artifact-preview 的类型分发、xlsx 清洗、pptx 分页逻辑是踩过坑的实现；裁剪原则——本项目产物枚举只含五类文档，fac-ai-panel 特有容器/上下文依赖全部剥离，保留纯渲染内核
3. **md 走既有 markdown.tsx**：项目已有渲染件，md 不移植 fac-ai-panel 的 JitViewer（避免重复建设），仅非 md 类型用移植件
4. **提示卡不打扰原则**：同 (基线， 类型) 的覆盖更新静默刷新列表，不重复出卡——与 ADR-012 "覆盖是正常动作"的心智一致；只有新登记才提示
5. **依赖增量最小**：移植前先核对 fac-ai-panel 各 Viewer 的三方依赖（docx-preview / sheet 解析等），package.json 只加本项目五类产物实际用到的
