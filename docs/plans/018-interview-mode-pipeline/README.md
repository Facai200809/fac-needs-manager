# 018：mobile 访谈模式管线（ADR-018）

## 目标

落地 ADR-018：单管线 + mode 装配（interview/questionnaire）、非挂起题卡直出（interview_question 三态）、条目级溯源 + 录音 chunk 归档、ASR 首问角色校准、访谈收敛信号（决策 7）、题卡 SSE + 历史 GET 双通道，最后更新安卓接入文档。

验证命令：`cargo check && cargo test`（全部通过），移动端接口经 `scripts/mobile-api-test.sh`（011 计划既有脚本扩展）实测。

## 用户决策记录（复用优先流程）

- 片段存储：**扩展 meeting_fragments**（加 start_sec/end_sec/segments 可空列），不新建表——复用 seq 体系与溯源留痕逻辑
- 条目溯源：**新增 SourceKind::Fragment**（ref_id = 片段 id）——录音跳转需直接定位带时间戳的片段行，message kind 无法承载
- 题卡存储：复用 chat_messages（ADR-018 决策 5），题卡 = interview_question 的 tool_result content JSON（`kind: "question_card"`），不建新表、不加 ContentBlock 变体（避免历史重放兼容风险）

## 架构总览

```
src/
├── shared/
│   ├── models/
│   │   ├── project.rs            [改] +mode +speaker_map 列
│   │   ├── meeting_fragment.rs   [改] +start_sec +end_sec +segments 列
│   │   ├── requirement_source.rs [改] SourceKind +Fragment
│   │   └── recording_chunk.rs    [新] 录音 chunk manifest 表
│   ├── schema/api.rs             [改] InterviewReportIn/Ack · RecordingChunkIn/Ack · QuestionCardDTO · 溯源增强
│   ├── events.rs                 [改] +EV_QUESTION_CARD
│   ├── interview_domain.rs       [新] 片段渲染 · 题卡解析 · 角色匹配（纯函数）
│   └── requirement_domain.rs     [改] fragment 溯源校验分支
├── agent/
│   ├── tools/
│   │   ├── mod.rs                [改] +ToolRegistry::interview()
│   │   └── interview_question.rs [新] 非挂起出题工具（三态）
│   └── store.rs                  [改] interview 历史折叠
├── worker/runner.rs              [改] 双提示词 · mode 路由 · 角色校准编排
├── gateway/
│   ├── api/interview.rs          [新] report · recording · questions GET
│   ├── sse.rs                    [改] +question_card stream
│   └── mod.rs                    [改] mobile 路由挂载
├── migration/                    [改] 新迁移
spec/                             [改] 三件套（步骤 08）
docs/android-api-guide.md         [改] 访谈模式接入章节（步骤 09）
```

## 步骤索引

| 步骤 | 文件 | 内容 | 依赖 |
|------|------|------|------|
| 01 | [01-schema-migration.md](./01-schema-migration.md) | 迁移与实体：mode/speaker_map/片段扩列/recording_chunks/SourceKind::Fragment | - |
| 02 | [02-mode-assembly.md](./02-mode-assembly.md) | mode 装配：双提示词、interview registry、interview max_turns | 01 |
| 03 | [03-interview-question-tool.md](./03-interview-question-tool.md) | interview_question 工具 + 题卡持久化 + NOTIFY | 02 |
| 04 | [04-interview-ingest-recording.md](./04-interview-ingest-recording.md) | interview/report 上报 + 录音 chunk 端点 | 01, 02 |
| 05 | [05-question-card-delivery.md](./05-question-card-delivery.md) | 题卡 SSE + 历史 GET + 需求溯源 DTO 增强 | 03, 04 |
| 06 | [06-speaker-calibration.md](./06-speaker-calibration.md) | 首问模糊匹配角色校准 | 03, 04 |
| 07 | [07-history-compaction.md](./07-history-compaction.md) | interview 模式历史折叠 | 02 |
| 08 | [08-spec-contracts.md](./08-spec-contracts.md) | spec 三件套契约更新 | 01-07 |
| 09 | [09-android-doc-acceptance.md](./09-android-doc-acceptance.md) | 安卓接入文档更新 + 全量验收 | 08 |

依赖关系图：

```
01 ──► 02 ──► 03 ──► 05 ──► 08 ──► 09
 │      │            ▲
 │      └──► 07      │
 ├──► 04 ──► 05      │
 └──► 04 ──► 06 ─────┘（06 依赖 03+04，产出汇入 08）
```

可并行：03 与 04（共同依赖 02）；06 与 07。

## 约定（继承 coding-rule.md）

- 依赖方向白名单不变；新领域函数归 shared（interview_domain 纯函数化，IO 编排留在 worker/gateway）
- DTO `#[serde(rename_all = "camelCase")]`；注释中文说明"为什么"
- 业务源码禁 unwrap/expect/println；错误 `?` 向上传播
- 迁移走 sea-orm migration，bin 启动 `Migrator::up` 自动执行
- 伪代码语言：Rust（pipeline.config.yaml `project.language`）
