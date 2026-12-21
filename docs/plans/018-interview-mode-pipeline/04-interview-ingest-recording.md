# 步骤 04：访谈上报与录音 chunk 端点

> 文件：`src/gateway/api/interview.rs`（新）、`src/gateway/mod.rs`（改）、`src/shared/schema/api.rs`（改）、`src/shared/requirement_domain.rs`（改）、`src/gateway/api/projects.rs`（改）
> 依赖：[步骤 01](./01-schema-migration.md)（表结构）、[步骤 02](./02-mode-assembly.md)（mode 路由）

---

## 目标

mobile 组新增两个端点：`POST /interview/report`（片段上行，interview 模式直通 Start）与 `POST /interview/recording`（60s 音频 chunk 落盘）；fragment 溯源校验进 requirement_domain；interview 项目创建时预置 open 基线。

---

## 模块结构

```
src/gateway/api/interview.rs   [新] ingest_report · upload_recording
src/gateway/mod.rs             [改] mobile 组挂载 2 条路由
src/shared/schema/api.rs       [改] InterviewReportIn/Ack · RecordingChunkIn/Ack
src/shared/requirement_domain.rs [改] SourceKind::Fragment 校验分支
src/gateway/api/projects.rs    [改] create_project 按 mode 预置基线
```

---

## 核心定义

```rust
// shared/schema/api.rs 新增 DTO（camelCase）
pub struct InterviewSegmentIn {
    pub speaker: String,          // ASR 说话人标签："用户A"
    pub start_sec: i32,
    pub end_sec: i32,
    pub text: String,
}
pub struct InterviewReportIn { pub segments: Vec<InterviewSegmentIn> }
pub struct InterviewReportAck { pub fragment_id: i64, pub seq: i32, pub job_id: i64 }
pub struct RecordingChunkAck { pub seq: i32, pub start_sec: i32, pub end_sec: i32 }

// gateway/api/interview.rs：POST /api/mobile/projects/{id}/interview/report
// 202=已落库并入队；400 校验失败；404 项目不存在
pub async fn ingest_report(...) -> ... {
    // 1. 校验：segments 非空、单段 text 长度 ≤ MAX_FRAGMENT_CHARS（复用常量）、
    //    start_sec < end_sec、时长 ≤ 单段上限（常量 SEGMENT_MAX_SEC=180，防误传整场录音）
    // 2. 项目存在且 mode == "interview"（questionnaire 项目打此端点 → 400 提示用 meeting/transcript）
    // 3. seq = 项目内 max+1（复用 ingest_transcript 的既有逻辑，抽公共助手）
    // 4. 片段落库：content = segments 文本拼接（全量保留），start_sec/end_sec 取首尾，
    //    segments = 原始分段 JSON
    // 5. interview 模式直通（ADR-018 决策 2：不经纪要前置）：
    //    render_fragment_turn(&fragment, project.speaker_map) → 用户消息落库（带 [fragment:{id}] 标注）
    //    → 入队 Start{content, batch=latest+1}
    //    （questionnaire 模式的 meeting/transcript 既有路径零改动）
}

// gateway/api/interview.rs：POST /api/mobile/projects/{id}/interview/recording
// 202=已落盘；400 校验失败；413 超限
pub async fn upload_recording(...) -> ... {
    // 1. 校验：query 参数 seq/start_sec/end_sec；body 为音频字节
    //    大小上限 RECORDING_CHUNK_MAX_BYTES = 8MB；时长 end-start ≤ 120s（60s 契约 + 余量）
    // 2. seq 幂等：seq 已存在则覆盖同路径文件 + 更新 manifest 行（重传场景）
    // 3. 落盘经 WorkspaceFs：recordings/{seq:03}.webm（domain 红线 §2）
    // 4. recording_chunks manifest 行 upsert
}

// requirement_domain.rs：fragment 校验分支（与 questionnaire/message 同构）
SourceKind::Fragment => {
    // 校验 ref_id 指向本项目真实存在的 meeting_fragments 行（interview 溯源，
    // 放行虚假引用等于溯源链造假——与既有校验同一理由）
}

// gateway/api/projects.rs：create_project 请求体加 mode 字段（缺省 questionnaire）
// mode == "interview" 时：建项目后立即调 baseline_domain 预置 open 基线
// （requirement_write 的 ADR-013 守卫要求 open 基线；开周期不是模型权）
```

---

## 调用关系

```
PAD ──POST /interview/report──► ingest_report
  ├─ 片段落库 meeting_fragments（seq/start/end/segments）
  ├─ render_fragment_turn ──► chat_messages(user, [fragment:id] 标注)
  └─ queue.enqueue(Start{content, batch})
        └─ worker run_one(Start) ──► mode 路由（步骤 02）

PAD ──POST /interview/recording──► upload_recording
  └─ WorkspaceFs.write(recordings/{seq}.webm) + recording_chunks upsert

LLM requirement_write(sources=[{kind:"fragment", ref_id:…}])
  └─ requirement_domain::write_requirement ──► 片段存在性校验 ──► requirement_sources 落库
```

---

## 设计要点

1. **interview 上报不走 Summarize job**（ADR-018 对 ADR-017 的模式内偏离）：溯源要求原文进上下文，纪要总结破坏"条目↔片段↔录音"对齐；questionnaire 模式的既有路径零改动
2. **seq 由服务端 max+1 分配**：复用 ingest_transcript 既有逻辑（抽公共助手，不复制）；PAD 重传同段会得到新 seq——一期接受（不做内容去重，网络问题后置）
3. **录音 chunk 幂等用 seq 覆盖**：不做断点续传协议（ADR-018 决策 3），chunk 级重传天然幂等
4. **interview 项目预置 open 基线**：绕开"模型先 baseline_create 才能写条目"的前置依赖——开周期属于项目初始化而非访谈对话职责；questionnaire 项目行为不变（首个 add 前模型仍需开周期）
5. **用户消息带 `[fragment:{id}]` 标注**：对齐既有 `[msg:id]` 溯源标注惯例，模型引用片段来源拿真实 id，杜绝编造 ref_id
