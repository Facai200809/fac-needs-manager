# 步骤 06：挂起问答卡片（SuspendCard）

> 文件：`frontend/src/components/SuspendCard.tsx`
> 依赖：[步骤 02](./02-types-api-client.md)（SuspendedCall 类型）

---

## 目标

渲染 HITL 挂起（agent_suspended / run_status.suspendedCalls）：问题列表 + 快捷选项按钮 + 自由答复输入，提交走对话页 handleSend。

## 模块结构

```
frontend/src/components/
└── SuspendCard.tsx   # 导出 SuspendCard（接收 SuspendedCall[] + onAnswer）
```

## 核心定义

```tsx
interface SuspendCardProps {
  calls: SuspendedCall[];                    // 每个 call 的 args.questions[] 平铺展示
  onAnswer(text: string): Promise<void>;     // 即 ChatPage.handleSend（答复文本）
}

function SuspendCard(props): ReactElement {
  // 展示（伪代码）：
  // 卡片头："Agent 等待你的回答"徽标（waiting 色）
  // 每 question：问题文本 + options 存在时渲染快捷选项按钮组；
  //   单题 → 点击即作答（onAnswer(option)）；多题 → 逐题选中后统一提交拼接文本
  //   无 options 或选"其他" → textarea 自由输入
  // 提交中禁用（防重复提交造成多次 Resume）
}
```

## 调用关系

```
ChatPage 消息流尾部 ──► SuspendCard(calls, onAnswer=handleSend)
                            └──► onAnswer ──► api.sendChat（gateway 生成 decisions → Resume）
```

## 设计要点

1. **问题来自 suspendedCalls[].args.questions**（ask_user.rs schema：text + options[]），不是 tool_result 的摘要文本——结构化数据才有按钮交互
2. **能点选就不打字**（ask_user 工具描述的对称设计）：有 options 一键作答；单题即点即发，多题合并一次提交
3. **提交防抖**：提交后 clearSuspend 立即收卡片（步骤 03 已提供），SSE run_started 到来前不再接受输入，避免重复 Resume
4. **多挂起调用平铺**：v1 ask_user 是唯一挂起点，calls 通常为 1；平铺渲染不编排，够用
5. **参考组件对照（README 约定）**：快捷选项交互先评估 devl 的 `fill-in-prompts`（安装源见 README），契合"能点选就不打字"则安装改造；不契合记录理由后用 coss 按钮组自组
