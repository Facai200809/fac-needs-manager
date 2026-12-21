# 步骤 09：需求看板 + 基线页

> 文件：`frontend/src/pages/RequirementsPage.tsx`
> 依赖：[步骤 02](./02-types-api-client.md)（api / RequirementOut / RequirementDetail / BaselineOut）

---

## 目标

跟随选中项目的需求看板（状态列视图）+ 需求详情抽屉（sources / clarifications）+ 基线快照列表与 diff 查看。全部只读。

## 模块结构

```
frontend/src/pages/
└── RequirementsPage.tsx   # 看板 + 基线两个区块上下排布；详情抽屉为页内组件
```

## 核心定义

```tsx
interface RequirementsPageProps {
  selectedProjectId: number | null;    // App 下发，与对话页共享
}

function RequirementsPage(props): ReactElement {
  // 看板：api.listRequirements → 按 status 分列（raw / clarifying / drafted / confirmed / baselined）
  //   列头：状态名 + 计数；卡片：title / version / updatedAt，点击 → 详情抽屉
  // 详情抽屉：api.getRequirement(pid, rid)
  //   基本信息（story 全文）+ acceptanceCriteria（JSON 数组渲染为清单）
  //   sources 表：kind / refId / quote（追溯链）
  //   clarifications 表：question / answer / status / 时间
  // 基线：api.listBaselines（versionNo 降序）
  //   列表行：versionNo / createdAt，点击 → api.getBaseline(pid, bid)
  //   diffFrom 有值 → 结构化渲染变更（增删改条目）；无值 → "首个快照"
}
```

## 调用关系

```
App(selectedProjectId) ──► RequirementsPage ──► api.listRequirements / getRequirement
                                            └──► api.listBaselines / getBaseline
```

## 设计要点

1. **只读页**：需求流转的唯一入口是 Agent（状态机走 shared 领域服务，ADR-004），前端只呈现——不做任何"手动改状态"按钮
2. **状态分列顺序固定**：raw → clarifying → drafted → confirmed → baselined 是领域状态机（ADR-004），列顺序即流程方向，卡片不做拖拽（无写端点）
3. **acceptanceCriteria / snapshot / diffFrom 是 JSON 值**：结构已知（需求条目数组 / 快照对象），按结构渲染而非裸 JSON；解析失败兜底显示格式化 JSON（防御 Agent 产出的形状漂移）
4. **详情拉取惰性**：列表只拉 listRequirements，详情与基线 diff 点击才请求——看板打开快
5. **参考组件对照（README 约定）**：看板分列视图优先评估 devl 的 `kanban-board`（安装源见 README），适配"状态分列 + 只读卡片"则安装改造（去掉拖拽写操作）；不适用记录理由后用 coss 卡片自组
