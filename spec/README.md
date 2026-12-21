# 行为契约（spec/）

本目录是三件套行为契约的唯一真源：代码变更必须同步契约，selfcheck 契约同步检查以此为准。

| 文件 | 覆盖源码 | 内容 |
|------|---------|------|
| [agent-contract.md](./agent-contract.md) | src/agent/ | run 状态机 / HITL 挂起恢复 / checkpoint 语义 |
| [api-contract.md](./api-contract.md) | src/gateway/ | REST 端点 + SSE 事件 + DTO 清单 |
| [database-contract.md](./database-contract.md) | src/shared/ + src/migration/ | 表清单 / 标识符表（selfcheck 自动修补目标） |

## 使用规则

1. **契约只写"对外承诺的行为"**，不写实现细节；每条可被 review 引用为基线。
2. 代码引入新对外行为时，必须同步在对应契约追加"标识符 + 行为描述"行。
3. `selfcheck.py` 按 `pipeline.config.yaml#spec_mapping` 比对源码与契约，缺失标识符自动补占位行，由人工/facai-contract 补语义。
4. database-contract 的标识符 = 表名，与 `contract_identifier_pattern`（`Alias::new("表名")`）对齐。
