# 步骤 08：LLM 配置页

> 文件：`frontend/src/pages/LlmPage.tsx`
> 依赖：[步骤 02](./02-types-api-client.md)（api / LlmProviderOut / LlmModelOut / 入参类型）

---

## 目标

provider / model 双表管理：登记、删除、默认模型标记，脱敏展示 apiKeySet。

## 模块结构

```
frontend/src/pages/
└── LlmPage.tsx   # 双表上下排布，单文件够用（不拆子组件文件）
```

## 核心定义

```tsx
function LlmPage(): ReactElement {
  // Provider 表：api.listProviders —— 列：name / adapter / baseUrl / apiKeySet(徽标 是/否) / enabled
  //   登记表单：name / adapter(select: openai|deepseek|anthropic|gemini|ollama) / baseUrl /
  //            apiKey 与 apiKeyEnv 二选一（env 优先，表单互斥提示）
  //   删除：DELETE 按名（确认后调用），后端无更新端点 → 删了重登
  // Model 表：api.listModels —— 列：name / provider / isDefault(徽标) / enabled
  //   登记表单：name / provider(select，选项来自 provider 列表) / isDefault(checkbox，
  //             置真时后端清零其他默认——api-contract LlmModelIn 语义)
  //   删除：DELETE 按名
  // 两个表单提交成功后各自刷新列表
}
```

## 调用关系

```
LlmPage ──► api.listProviders / createProvider / deleteProvider
        └──► api.listModels / createModel / deleteModel ──► /api/llm/**
```

## 设计要点

1. **apiKey 只写不读**：出参仅 apiKeySet 布尔脱敏，表单提交后清空输入框，不回显——与后端脱敏语义对称
2. **删除替代编辑**：后端 v1 只提供 POST + DELETE，前端不做"编辑"假象，表单顶部注明"改配置=删除重登"
3. **isDefault 置真的互斥由后端保证**：前端只透传布尔，不本地清理其他行——单一事实源在服务端
4. **provider 下拉联动**：model 登记的 provider 选项来自已登记 provider 名（逻辑名），无 provider 时提示先登记
