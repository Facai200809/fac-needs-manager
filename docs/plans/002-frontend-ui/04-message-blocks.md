# 步骤 04：ContentBlock 渲染组件

> 文件：`frontend/src/components/MessageBlocks.tsx`
> 依赖：[步骤 02](./02-types-api-client.md)（ContentBlock 类型）

---

## 目标

把一条消息的 ContentBlock[] 渲染为对话气泡内部结构：四种块各得其所，tool 往来可读。

## 模块结构

```
frontend/src/components/
└── MessageBlocks.tsx    # 导出 MessageBlocks（接收 ContentBlock[]）
```

## 核心定义

```tsx
// 渲染规则（伪代码）
function MessageBlocks(props: { blocks: ContentBlock[] }): ReactElement {
  // text        → 正文段落（保留换行），一个块一段
  // reasoning   → 折叠面板（coss collapsible），默认收起，标题"思考过程"
  // tool_use    → 徽标行：工具名 + args 折叠 JSON（默认收起）
  // tool_result → 归属其 toolUseId 对应的 tool_use 行内展示：
  //               is_error=true 红色徽标"失败"；suspended=true 不渲染正文
  //               （挂起摘要由挂起卡片呈现，步骤 06），普通结果灰字折叠
}
```

## 调用关系

```
ChatPage 消息气泡 ──► MessageBlocks(blocks) ──► coss 组件（collapsible / badge）
```

## 设计要点

1. **tool_result 跟随 tool_use 展示而非独立气泡**：对话时序是 tool_use → tool_result 相邻出现，归属渲染让"调了什么 / 返回了什么"一眼配对
2. **suspended=true 的 tool_result 不渲染**：其 content 是 ask_user 问题摘要文本，挂起卡片已结构化呈现同样信息，双份展示是噪音
3. **默认折叠工具往来**：调试时需要展开看 args JSON，平时只看工具名徽标——可读性优先
4. **参考组件对照（README 约定）**：reasoning / 工具过程展示先评估 devl 的 `working-out-loud`、`footnoted-answer`（安装源见 README 参考组件表），适用则安装改造，不适用记录理由后用 coss 组件自组
