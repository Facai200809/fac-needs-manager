# 步骤 07：前端「产品原型」页

> 文件：`frontend/src/components/AppLayout.tsx` · `frontend/src/App.tsx` · `frontend/src/pages/PrototypePage.tsx`（新）· `frontend/src/lib/api.ts` · `frontend/src/types.ts`
> 依赖：步骤 03（端点）、06（事件语义）

---

## 目标

导航加「产品原型」项，独立页面：基线版本切换 + HTML iframe 预览 + 生成按钮 + 生成状态。复用项目已有组件（coss），按钮一律 coss 组件。

---

## 模块结构

```
frontend/src/
├── components/AppLayout.tsx    [改] NAV_ITEMS 插入 { path: '/prototype', label: '产品原型', icon: ShapeIcon 系 }
├── App.tsx                     [改] <Route path="prototype" element={<PrototypePage …/>} />
├── pages/PrototypePage.tsx     [新] 页面主体
├── lib/api.ts                  [改] generatePrototype / 复用 listArtifacts / listBaselines
└── types.ts                    [改] PrototypeGenerateIn/Ack
```

---

## 核心结构（伪 JSX）

```tsx
// PrototypePage 数据流：
// baselines = useQuery(listBaselines) → sealed 基线列表（versionNo 降序）
// selectedBaseline = 默认最新 sealed
// prototypeArtifacts = useQuery(listArtifacts) 过滤 artifactType==='prototype' && baselineId===selectedBaseline
// runStatus = useProjectStream 过滤 batch===0 的 run_status（生成中/失败/完成三态）

function PrototypePage() {
  // 顶栏：基线版本 Select（仅 sealed 基线）+ [生成产品原型] Button（coss，sealed 基线可用）
  // 生成中：Button disabled + 状态提示（run_status running；失败显示 error 文本）
  // 主体：iframe src=`/api/projects/{pid}/artifacts/{aid}/preview/index.html`
  //       无原型 → 空态卡（"该基线尚未生成产品原型"）
  // artifact_updated 事件 → 重拉 artifacts（覆盖后刷新预览）
}
```

---

## 调用关系

```
PrototypePage ── listBaselines / listArtifacts（GET 既有端点）
              ── POST /prototype（generatePrototype）
              ── useProjectStream：run_status(batch=0) 状态三态 + artifact_updated 刷新
              ── iframe ← GET /artifacts/{aid}/preview/index.html（步骤 03 预览端点）
```

---

## 设计要点

1. 版本切换 = 切基线（ADR-021 Q7 定稿）：原型与基线一对一，无独立版本体系；Select 数据源直接复用需求看板的 baselines 端点
2. 原型行定位复用 artifacts 列表端点（artifactType 分组既有约定），前端过滤，不加专用端点
3. 聊天流零侵入：对话页对 batch=0 的 run_started/run_finished 忽略（对话页现按 runId 跟踪当前聊天 run，原型 run 不进其跟踪集——编码时核实 ChatPage 的事件过滤口径并补 batch>0 判断）
4. iframe 直嵌预览端点：同源免鉴权问题；生成失败保留原 iframe 内容，错误只在状态区显示
5. 前端验收由用户人肉完成（项目约定）：本步骤交付即通知用户查看，Agent 不启动浏览器
