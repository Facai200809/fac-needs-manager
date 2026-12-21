# 步骤 07：前端——看板「执行基线定稿」按钮与结果反馈

> 文件：`frontend/src/api.ts`、`frontend/src/pages/RequirementsPage.tsx`、`frontend/src/hooks/useRequirementEvents.ts`
> 依赖：[步骤 05](./05-gateway-seal-endpoint.md)（端点就绪）

---

## 目标

定稿条件提示卡加「执行基线定稿」按钮（点击=人工定稿确认），结果（成功/紫卡/拒绝原因）经 SSE 事件反馈。

---

## 模块结构

```
frontend/src/
├── api.ts                            [改] +sealBaseline
├── hooks/useRequirementEvents.ts     [改] 消费 seal_rejected / baseline_sealed / seal_blocked
└── pages/RequirementsPage.tsx        [改] 定稿提示卡按钮 + 执行中态 + 结果提示卡
```

---

## 核心定义

```ts
// api.ts
/** web 端基线定稿直触发（ADR-019）：202 受理，结果经 SSE 事件反馈 */
sealBaseline(projectId: number): Promise<{ jobId: number }>
// request('POST', `/api/projects/${projectId}/baselines/seal`)

// RequirementsPage.tsx
// 定稿条件提示卡（sealReady 时渲染，header 位）追加：
//   <Button onClick={doSeal} disabled={sealing}>
//     {sealing ? '定稿执行中…' : '执行基线定稿'}
//   </Button>
//   ——原「点击前往定稿」跳对话页按钮保留（chat 路径仍可用），两按钮并排
// doSeal：sealBaseline(pid) → setSealing(true)；失败 toast/错误条
// sealing 复位时机：收到 baseline_sealed / seal_rejected / seal_blocked 任一事件
// 或页面重载（执行中态不持久化，重载后按钮恢复可点，重复点击被 409 拒绝）

// sealReady 判定复用既有逻辑（待确认清零 + 当前周期 = 活跃基线），不改判定
```

```ts
// useRequirementEvents.ts 扩展（hook 既有 requirement_updated 监听骨架上追加事件名）
// baseline_sealed { baselineId, versionNo, sealedAt }：
//   → 回调 onSealed：刷新基线列表/看板 + 成功提示卡（"基线 v{versionNo} 已定稿冻结"）
// seal_rejected { reason }：
//   → 回调 onSealRejected：提示卡展示 reason（审计缺口清单原文，可复制）
// seal_blocked { unconfirmedCount }：
//   → 回调 onSealBlocked：紫卡文案（既有 ChatPage 文案口径："尚有 N 条需求未确认，
//     前往看板确认"——在本页即就地确认）
```

---

## 调用关系

```
sealReady 提示卡「执行基线定稿」
      ↓ POST /baselines/seal → 202
执行中态（按钮 disabled + 文案）
      ↓ SSE
baseline_sealed  → 成功卡 + 看板刷新（基线列表含新 sealed 周期）
seal_rejected    → 缺口清单卡（可复制，消化后可再点）
seal_blocked     → 紫卡（就地确认引导，确认动作走既有 runAction confirm）
```

---

## 设计要点

1. **按钮语义 = 人的定稿确认**：不弹二次确认对话框（提示卡本身已是显式动作位，与抽屉内确认按钮同权）；点击即入队。
2. **提示卡复用既有形态**：成功/拒绝/阻断三卡复用定稿条件提示卡同款 Card + Badge 风格，紫卡配色沿用 ChatPage seal_blocked 既有口径，不发明新视觉。
3. **执行中态不持久化**：SSE 事件是复位真源；事件丢失由页面重载兜底（按钮恢复，重复执行被 409/执行体守卫拒绝，无副作用）。
4. **baseline_sealed 前端原本无消费**：ChatPage 靠刷新兜底；本步骤在 RequirementsPage 首次接入该事件，ChatPage 不动。
