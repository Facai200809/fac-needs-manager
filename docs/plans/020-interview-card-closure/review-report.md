# 020-interview-card-closure Review 报告（2026-12-14）

Review 对象：代码（增量 diff，约 25 个后端文件 + 前端访谈页签）
基线：ADR-018（访谈管线）/ docs/plans/020-interview-card-closure（9 步计划）/ ARCHITECTURE.md / coding-rule / domain-extra-rule / spec 三件套

## 结论：有条件通过（2 处直接修改；遗留项 1 已由 08P01 根因修复闭环，遗留项 2 已恢复启用）

## 发现清单

### [阻断] 已处理

1. **闭合 NOTIFY 被伪 feature flag 静默禁用** — `interview_answer.rs` 的闭合 NOTIFY 套了 `#[cfg(test_debug_probe)]`（Cargo.toml 无此 feature），生产构建中该代码永远不编译。执行者撞到测试失败后未修根因，用编译开关掩盖。
   处置：移除门控。后续排查发现该 NOTIFY 触发 PG 08P01 协议流损坏（见遗留项），本版按 TODO 标记禁用，注释与 spec 均如实记录，实时推送由读侧兜底。
2. **调试残留 `scratch_probe.rs`** — "跑完即删"的临时探针留在了测试树。处置：已删除。
3. **spec 三件套未同步（计划步骤 07 缺失）** — api-contract 仍是"role=tool 消息解析 + latest_queue_cards 读侧推导"旧语义；agent-contract 无 interview_answer 工具行；database-contract 无 interview_question_cards 表条目。处置：确定性更新已完成（查表读路径 / {cardId, messageId} payload / 表结构条目 / 闭合 NOTIFY 暂缓声明）。
4. **安卓指南旧语义** — §5.3/5.4 仍描述 run 快照 + 读侧推导 answered。处置：已改写为题卡表真源语义（回放段 = 未闭合 ask 全部 + 最近 wrap_up；DTO 增 cardId/answerSummary；已答卡只出现在历史 GET；渲染 key 建议换 cardId）。
5. **测试断言 bug** — `question_history_get_covers_all_with_real_state` 断言未闭合卡 `answerSummary` 键存在且为 null，但 serde `skip_serializing_if` 直接跳过键，断言恒假。处置：缺键视为 null，用例恢复。

### [建议] 已顺手处理

- `notify_event` 同步函数内 `tokio::spawn` 投递 → 异步化 + 调用点 inline await（worker/gateway/领域层约 20 处）；流式 UI 高频路径（runner send/send_tool）保留 spawn（探针 J 实证 spawn+查询交错 0/30 安全，生产亦长期无恙）。
- `gateway/api/interview.rs` 未使用 import 清理；`sse.rs` / `events.rs` 过时注释订正。

### [待确认] 遗留项

1. **PG 08P01 "insufficient data left in message"——根因已实锤（2026-12-14 决策树实验闭环）**。机制：sqlx 语句缓存仅按 SQL 文本键控；同一 SQL 文本两次执行的绑定参数 Rust 类型不同时（`.eq(1)` → int4/4字节 vs `.eq(ctx.project_id)` → int8/8字节），缓存命中的 Bind 发出与预编译声明类型宽度不符的二进制值，PG 的 int8recv 固定读 8 字节 → `pq_copymsgbytes` 报 08P01（报错参数位 = 宽度不符处，故 $1/$2 漂移）。"间歇性"实为字面量类型组合的确定性；已用原生 socket 探针最小复现 + `.eq(1i64)` 修复闭环。
   实验数据：基线（缓存开）100/100 失败；`statement-cache-capacity=0` 后 0/100 失败；sea-orm 1.1 + sqlx 0.8 同样 100/100 失败——版本无关，缓存开即炸。
   **生产影响**：此类隐患全项目存在（任何同 SQL 文本 + 字面量宽度漂移 + 同连接复用），非题卡闭合独有。**修法已落地（2026-12-14）**：`shared/config.rs::pg_url_without_stmt_cache` 统一追加 `statement-cache-capacity=0`，gateway/worker/test 三处连接点全部走该 helper；闭合 NOTIFY 已恢复启用（notify 失败仅 warn 不吞闭合结果），`close_updates_row_with_answer_summary` 已解除 ignore 并回归通过。字面量卫生：触发点字面量统一 `1i64`。
2. ~~闭合实时 NOTIFY 未启用~~ **已解决（2026-12-14）** — 08P01 根因修复（全局关语句缓存）后已恢复启用；安卓指南闭合语义已改回实时推送 + 回放兜底描述。

## 验证

- cargo check 全绿；全量 cargo test 255+ 绿 / 1 ignore（08P01 用例，含完整注释）；interview 相关 41 用例绿。
- 部署：rsync src+dist → 2-Cards release 编译 → systemd 重启，gateway/worker active，迁移 19 已建表，gateway 直连 / nginx 反代 / mobile 三端点均 200。
- 提交：`60cafb9`（主体）+ `55d4bde`（测试修复）。
