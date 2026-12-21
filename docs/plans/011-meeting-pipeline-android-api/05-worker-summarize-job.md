# 步骤 5：worker Summarize 分支——纪要落盘 → 消息投影 → Start

> 文件：`src/worker/runner.rs`（run_one 增 Summarize 分支）
> 依赖：[步骤 1](./01-foundation.md)（实体/JobKind/配置）· [步骤 3](./03-run-serialization.md)（串行闸口）· [步骤 4](./04-summarizer.md)（执行体）

---

## 目标

worker 消费 `Summarize` job：读片段 → 调纪要执行体 → 纪要小节追加进 workspace 纪要文件 → 片段行回写 summary → 纪要片段构造用户消息（对话投影）落库 → 入队 `Start` run，实现"每片段实时驱动现有管线"。

---

## 模块结构

```
worker/runner.rs   ← JobKind::Summarize 分支（与 Start/Resume 并列的第三执行路径）
```

---

## 核心定义

```rust
// ── worker/runner.rs：run_one 的 job.kind match 增分支 ──

JobKind::Summarize => {
    // payload { fragmentId }
    // 1. 取 fragment（校验属于 project_id；None → fail job "片段不存在"）
    // 2. WorkspaceFs::open(&cfg.workspace_root, project_id)
    //      read("meeting-minutes.md") → 既有纪要（不存在按空）
    //      tail 截取（TAIL 常量，如末尾 4000 字符）作 prev_minutes_tail
    // 3. summarizer::summarize_fragment(...) =>
    //      Ok(Some(section))  → section 为纪要小节
    //      Ok(None)           → 回退：section = "### 片段 N（纪要总结失败，原文）\n{fragment.content}"
    //                           （warn 日志；流程继续——纪要是增强不是闸门）
    //      Err(e)             → finish 无关；queue.fail(job.id) 后 return（调用环境故障）
    // 4. 纪要文件写回（全量重写 = 既有内容 + "\n\n" + section；WorkspaceFs.write）
    // 5. fragment.summary = section 落库（溯源：片段 ↔ 纪要小节绑定）
    // 6. 用户消息投影落库（chat_message，role=user）：
    //      content = [{type:"text", text:"以下是会议纪要片段（第 {seq} 段），请结合此前上下文继续推进：\n{section}"}]
    //      batch = 最新 run.batch + 1（无 run 则 1），run_id = None
    // 7. 入队 Start { content: 投影文本, batch }（payload 语义同 post_chat Start 路径）
    // 8. queue.complete(job.id)
}
```

---

## 调用关系

```
queue.claim（串行闸口，步骤 03）
  └► run_one / JobKind::Summarize
       ├► agent::summarizer::summarize_fragment          （agent 层）
       ├► WorkspaceFs read/write meeting-minutes.md      （shared，受限读写）
       ├► meeting_fragments.summary 回写                  （shared 实体）
       ├► chat_message 插入（用户消息投影）                （shared 实体）
       └► queue.enqueue(Start) → 下轮 claim 消费 → 现有 Start 路径跑 run
```

---

## 设计要点

1. **Start 输入 = 纪要小节而非转写原文**：ADR-017 决策 2 的"标准输入"语义；转写原文只留 fragment.content 溯源，不进对话（上下文增长被纪要压缩天然抑制）。
2. **投影消息真源仍是对话消息表**：与 ADR-010 延续 run 的问卷投影同哲学——消息表是对话历史真源，纪要文件是文档副产品（对照"文档是副产品"项目定位），两者各司其职。
3. **纪要文件走 WorkspaceFs**：workspace/{project_id}/meeting-minutes.md 是项目内实现细节，满足 domain-extra-rule §2；前端不呈现（未来产物登记可另行纳入 artifact 体系，本期不做）。
4. **Start 不指定 provider/model**：会话级 LLM 指定是用户行为，会议驱动走配置默认（与问卷延续 run 默认值语义一致）。
5. **job 失败不重试**：Err（调用环境故障）直接 queue.fail，片段行保留（summary 仍 None）可人工排查；不给 Summarize 设计自动重试，避免坏片段反复烧预算。
