# 步骤 08：契约同步 + 安卓文档修订 + 全量验收

> 文件：`spec/api-contract.md`、`spec/agent-contract.md`（如涉及）、`docs/android-api-guide.md`
> 依赖：[步骤 03](./03-gateway-questions-single-source.md)、[步骤 05](./05-gateway-seal-endpoint.md)、[步骤 06](./06-frontend-card-single-source.md)、[步骤 07](./07-frontend-seal-ui.md)

---

## 目标

行为契约与安卓接入文档同步单通道/web seal 语义，测试与编译全量验收。

---

## 模块结构

```
spec/api-contract.md        [改] 题卡 GET/SSE 语义 + seal 端点 + seal_rejected 事件
docs/android-api-guide.md   [改] 5.3/5.4/流程图/自测脚本按单通道重写
```

---

## 核心改动

### spec/api-contract.md

1. `GET /api/mobile/projects/{id}/interview/questions`：游标语义 after=card_id、含孤儿卡、返回集不再要求 message_id 非空。
2. `GET /api/mobile/projects/{id}/stream/questions`：事件唯一 `question_cards_changed` 无 payload；回放段为空；客户端收到信号/重连后重拉 GET。
3. `POST /api/projects/{id}/baselines/seal`：202 { jobId } / 409 无 open 基线或已 sealed / 404；结果事件 baseline_sealed / seal_blocked / seal_rejected 语义与触发条件。
4. 事件表：question_card_updated 删除，新增 question_cards_changed、seal_rejected。

### docs/android-api-guide.md

1. 5.3 待问队列：SSE 只收信号；队列视图 = GET 全量中 status=ask 卡 + 最近 wrap_up 卡（客户端过滤规则写明）。
2. 5.4 题卡历史：after 游标改 cardId；含孤儿卡说明。
3. 5.5 业务流程图：重建队列 = GET 拉取后本地过滤（原"重连回放段整体重建"改为"信号触发 GET 重拉"）。
4. 自测脚本 android-api-test.py 中涉及 question_card_updated 的断言同步改（脚本在仓库内则改，否则标注差异）。

---

## 测试计划（归口 src/test/）

| 文件 | 用例 |
|------|------|
| `test/gateway/interview_api.rs` [改] | 游标 card_id 翻页；message_id=NULL 孤儿卡出现在历史分页 |
| `test/gateway/interview_sse.rs` [改] | SSE 收到 question_cards_changed 空 payload 信号；回放段为空 |
| `test/worker/runner_seal.rs` [新] | Seal job：AllClosed 成功（baseline 转 sealed + baseline_sealed 事件）；OpenGaps → seal_rejected 且基线保持 open；UnconfirmedItems → seal_blocked；无 open 基线 → seal_rejected |
| `test/gateway/baseline_seal_flow.rs` [改] | POST /baselines/seal 202 入队；409 无 open 基线；409 已 sealed |
| `test/agent/interview_answer_tool.rs` [核对] | 闭合 NOTIFY 事件名断言改为 question_cards_changed |

---

## 验收命令

```bash
cargo check          # 编译
cargo test           # 全量测试（FDE_TEST_DATABASE_URL 指向独立 fnm_test 库，严禁开发库）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
cd frontend && npm run build   # 前端编译
```

前端人工验收（按用户约定不由 Agent 启动浏览器）：Agent 启动 gateway/worker/vite 后交用户看——①未闭合卡「回复」按钮预填与闭合闭环 ②看板定稿按钮执行链路与结果卡 ③安卓 PAD 队列与 web 未闭合数一致。
