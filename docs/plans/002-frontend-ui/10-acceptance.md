# 步骤 10：端到端验收与收尾

> 文件：无新源码（验收 + 契约补录 + git）
> 依赖：步骤 01~09 全部

---

## 目标

全链路浏览器实测、契约补录、前端入库推送。

## 验收清单

### 编译与构建

```
cd frontend && npx tsc --noEmit && npm run build   # 零错误
cd . && cargo check                                # 后端不受影响
python .agents/skills/facai-selfcheck/scripts/selfcheck.py --fast   # FAIL=0（前端不在检测范围）
```

### 启动全栈

```
python3 /tmp/fnm_daemon_start.py          # gateway(:8080) + worker daemonize
cd frontend && npm run dev                # vite dev server
```

### 浏览器实测链路（按序，每步通过才继续）

1. 项目管理页：建项目（带 1 个附件如 xlsx）→ 列表出现、自动选中
2. 对话页：选中项目发消息 → run_started → 流式气泡逐句出现
3. LLM 配置页：登记 provider（apiKey 填真值）→ apiKeySet=是；登记 model 设默认
4. 对话页指定该 provider/model 重发消息 → 走指定 LLM（日志确认）
5. 触发 ask_user 挂起 → 挂起卡片出现（问题 + 选项按钮）→ 点选项作答 → 卡片收起、run 续跑
6. 自由文本答复 → 同样 Resume 成功
7. run_finished → 流式气泡落定为正式消息
8. 需求看板：对话产出需求后看板出现条目 → 详情抽屉 sources/clarifications 有值
9. 基线：对话中确认基线后列表出现快照 → diff 渲染
10. 刷新页面 → 历史消息回放完整、无重复；挂起中刷新 → 卡片经 run_status 恢复
11. SSE 代理验证：dev server 下 EventSource 不缓冲断流；断网重连 → Last-Event-ID 补拉不重复

### 收尾

- **契约补录**：spec/api-contract.md 追加 `/api/llm/providers`（GET/POST/DELETE）与 `/api/llm/models`（GET/POST/DELETE）端点行——后端已实现但契约遗漏，确定性变更直接补
- **配置三处同步**：无新增配置项，跳过
- **ARCHITECTURE.md**：已在决策阶段同步（frontend/ + coss），确认无需再改
- **git 入库**：frontend/ 全量 + 计划 + ADR-008 + 契约补录，一次提交推送 origin main（node_modules 已被 vite 模板 .gitignore 覆盖，确认无 .env 入库）

## 设计要点

1. **验收按依赖链排序**：先 LLM 配置再指定 LLM 对话，先挂起再答复，先产出需求再看板——每步依赖前步产物
2. **第 10/11 条是回归防线**：回放去重与 Last-Event-ID 补拉是本前端最易出错的两个点（本地 summary 消息与回放消息双份），必须实测
3. **契约补录放在验收后**：端点行为以实测通过的为准录入，避免照抄代码未经运行验证
