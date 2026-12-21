# 005 - 产物归属基线与前端呈现（ADR-012）

> 验证命令：`cargo test` + `cd frontend && npm run build` + 浏览器验收
> 决策依据：`decisions/012-artifact-owned-by-baseline.md`
> 前置：[004 计划](../004-requirement-baseline-system/README.md) 已落地（artifact_registry 需要活跃基线语义）

## 目标

产物去版本化归属基线：artifact_registry 两参数（路径 + 类型），open 期同 (基线， 类型) 覆盖、sealed 冻结；gateway 提供列表与预览文件接口；前端产物页签落地（手风琴 + 卡片 + SideSheet 预览 + 对话提示卡）。

## 架构总览

```
src/
├── migration/m20251204_000002_artifacts_table.rs   [新] artifacts 表
├── shared/models/artifact.rs                       [新] 实体 + ArtifactType 枚举
├── shared/schema/api.rs                            [改] ArtifactOut
├── shared/artifact_domain.rs                       [新] 登记唯一入口（搬运+覆盖+冻结守卫）
├── agent/tools/artifact_registry.rs                [新] 两参工具
├── gateway/api/artifacts.rs                        [新] 列表 + 预览文件流
├── gateway/mod.rs                                  [改] 路由
└── test/{shared/gateway/agent}/artifact_*.rs       [新]
frontend/src/
├── components/artifacts-panel.tsx                  [新] 手风琴 + 产物卡片
├── components/artifact-preview-sheet.tsx           [新] SideSheet 预览（移植 fac-ai-panel f-artifact-preview）
├── components/ArtifactHintCard.tsx                 [新] 对话内提示卡
└── pages/ChatPage.tsx                              [改] SSE 接入 + 三处挂载
```

## 步骤索引

| 步骤 | 文件 | 内容 | 依赖 |
|------|------|------|------|
| 1 | [01-migration-entity.md](./01-migration-entity.md) | artifacts 表 + 实体/DTO | 004 全部 |
| 2 | [02-artifact-domain.md](./02-artifact-domain.md) | 登记领域服务 + artifact_registry 工具 | 1 |
| 3 | [03-gateway-api.md](./03-gateway-api.md) | 产物列表 + 预览文件接口 + SSE | 2 |
| 4 | [04-frontend-panel.md](./04-frontend-panel.md) | 产物页签：手风琴 + 卡片列表 | 3 |
| 5 | [05-frontend-preview.md](./05-frontend-preview.md) | SideSheet 预览移植 + 对话提示卡 | 4 |
| 6 | [06-contract-acceptance.md](./06-contract-acceptance.md) | 契约同步 + 测试 + 全链路验收 | 全部 |

## 依赖关系图

```
004（基线体系）──► 01 迁移实体 ──► 02 领域服务+工具 ──► 03 gateway API ──► 04 产物页签 ──► 05 预览+提示卡 ──► 06 验收
```

## 约定

- 文件读写一律 WorkspaceFs（domain-extra-rule §2）；布局 `{workspace_root}/project-{id}/artifacts/`
- 前端组件优先级按 AGENTS.md：复用 ui/accordion、ui/sheet 既有件；预览渲染移植 fac-ai-panel
- DTO camelCase；枚举 TEXT；雪花 ID；中文注释
