# 步骤 05：看板定稿按钮改预填对话 + 删直触发前端残余

> 文件：`frontend/src/pages/RequirementsPage.tsx`、`frontend/src/hooks/useRequirementEvents.ts`、`frontend/src/api.ts`
> 依赖：[步骤 01](./01-backend-remove-seal-job.md)（端点删除后前端必须同步，否则 404）

---

## 目标

看板「执行基线定稿」按钮从直调端点改为预填对话指令（跳转对话页），删除 sealing 执行中态与 seal_rejected 结果卡；`baseline_sealed` / `seal_blocked` SSE 事件卡保留（模型调工具路径仍触发）。

---

## 模块结构

```
frontend/src/api.ts                       删 sealBaseline
frontend/src/hooks/useRequirementEvents.ts
                                          删 seal_rejected 监听 + SealRejectedEvent 类型（保留 sealed/blocked）
frontend/src/pages/RequirementsPage.tsx
                                          删 sealing / sealResult.rejected 分支 / doSeal
                                          按钮改 goChatWithPrompt 预填 + 跳转（与"点击前往定稿"合并）
```

---

## 核心定义

```tsx
// RequirementsPage sealReady 提示卡按钮区（伪代码）：
//   <Button onClick={() => goChatWithPrompt(SEAL_INSTRUCTION_PROMPT)}>
//     执行基线定稿
//   </Button>
//   <Button onClick={() => goChatWithPrompt('我想继续补充新需求：')} variant="outline">
//     继续去加需求
//   </Button>
// 三个按钮并为两个；"点击前往定稿"与"执行基线定稿"合并为前者（指令文案升级）

// const SEAL_INSTRUCTION_PROMPT =
//   '当前基线所有需求条目均已确认，请发起基线定稿：先出定稿确认卷让我确认，' +
//   '确认后调用基线闭合工具执行定稿；若审计返回缺口清单，请先消化缺口（出题/改稿）再闭合。'
```

保留的 SSE 结果卡（useRequirementEvents / RequirementsPage 不删）：

- `baseline_sealed` → 绿色"基线 v{versionNo} 已定稿冻结"卡（模型工具路径成功仍触发）
- `seal_blocked` → 紫色"尚有 N 条未确认"卡（模型工具路径 UnconfirmedItems 仍触发）

删除：

- `seal_rejected` 监听、`SealRejectedEvent` 类型（后端事件已删）
- `sealing` 状态、`sealResult.kind === 'rejected'` 分支、`doSeal` 函数、`api.sealBaseline`

---

## 调用关系

```
按钮点击 → navigate('/chat') + promptPrefill(SEAL_INSTRUCTION_PROMPT)
        → 用户发送 → agent run → ask_user 出确认卷 → 提交 → baseline_seal 工具
        → SSE baseline_sealed（本页绿卡）/ seal_blocked（紫卡）
```

---

## 设计要点

1. **不自动发送**：预填类动作既有约定，用户草稿权在人（与"点击前往定稿"原行为一致）。
2. **结果卡保留而非删除**：`baseline_sealed`/`seal_blocked` 是模型工具路径的实时反馈，看板页是"就地确认"主场，SSE 提示卡让用户不切页即知结果。
3. **指令文案要求显式闭环**：预填指令明确"出确认卷 → 确认 → 调闭合工具 → 缺口先消化再闭合"，降低模型漏调工具的概率（守卫兜底安全方向）。
4. **api.ts 删 sealBaseline** 后 `npm run build` 必须零 TS 错误（类型面同步收口）。
