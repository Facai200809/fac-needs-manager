# 步骤 6：契约同步 + 测试 + 全链路验收

> 文件：`spec/{database,agent,api}-contract.md`、`src/test/**`
> 依赖：步骤 1–5 全部

---

## 目标

spec 三件套同步；后端测试覆盖登记守卫与接口；前后端全链路浏览器验收。

---

## 模块结构

```
spec/database-contract.md   [改] artifacts 表行
spec/agent-contract.md      [改] ToolRegistry 八件 + artifact_registry 行为描述
spec/api-contract.md        [改] artifacts 两端点
src/test/shared/artifact_domain.rs        [新]
src/test/gateway/artifacts_api.rs         [新]
src/test/agent/artifact_registry_tool.rs  [新]
```

---

## 核心定义（测试清单 = ADR-012 语义清单）

```
artifact_domain：
  - 无 open 基线 → NoOpenBaseline
  - 登记：源文件搬运到 artifacts/{type_dir}/{日期}-baseline{n}.{ext}，源文件删除
  - 同 (基线,类型) 二次登记 → 覆盖：登记行路径更新 + 新文件替换 + 无新行（唯一索引兜底）
  - sealed 基线 → register 一律 BaselineSealed（含对新类型的首次登记）
  - 源文件不存在 → SourceMissing；越界路径 → InvalidPath
  - list_artifacts 联查 baseline_version_no 正确

gateway API：
  - GET /artifacts → 列表 + typeLabel camelCase
  - GET /artifacts/{aid}/file → 200 文件流 + 正确 Content-Type；404 兜底
  - notify_event(EV_ARTIFACT_UPDATED) 信封 <8000B

工具（tool_dispatch 风格）：
  - spec 注册 + input_schema 两参校验
  - NoOpenBaseline / BaselineSealed / SourceMissing → error 结果（引导文案）
  - 成功 → ok 结果含 finalPath
```

## 验收清单（浏览器，前端服务 + gateway + worker 全新构建后）

```
1. 新建项目 → 工作面板产物页签空态正常
2. 对话驱动模型产出文档并调 artifact_registry（无 open 基线场景）→ 工具 error，对话可见引导
3. 有 open 基线时登记产物 → 产物页签出现卡片（类型分组 + 手风琴 Trigger 图标/文字/计数）
4. 再次登记同类型 → 卡片更新（无重复行），对话无重复提示卡
5. 点卡片 → SideSheet 80% 宽预览：md/docx/xlsx 各验一例；未知类型走下载兜底
6. 对话内提示卡出现（新登记），点击 → 打开同一预览
7. seal 基线后再登记 → 工具 error "产物冻结"；已登记产物预览仍可读
8. cargo test 全绿 + clippy 零警告 + selfcheck 全过 + npm run build 成功
```

---

## 设计要点

1. **测试与 ADR-012 决策段一一对应**：覆盖语义（open 可覆盖 / sealed 拒绝）是本计划的灵魂，失败路径测试必须齐全
2. **契约同步纪律**：database-contract 表行由 selfcheck 自动补，行为语义（唯一入口、覆盖口径、冻结守卫）人工改写；agent-contract 的 ToolRegistry 行从"v1 三件"改写为八件清单
3. **验收按用户截图场景走**：步骤 3/5/6 对应截图中"产物列表 + 预览 + 对话提示卡"三个标注点
