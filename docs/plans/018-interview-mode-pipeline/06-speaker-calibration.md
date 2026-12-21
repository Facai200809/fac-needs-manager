# 步骤 06：ASR 说话人角色校准——首问模糊匹配

> 文件：`src/shared/interview_domain.rs`（改）、`src/worker/runner.rs`（改）
> 依赖：[步骤 03](./03-interview-question-tool.md)（题卡原文）、[步骤 04](./04-interview-ingest-recording.md)（片段与 speaker_map 存储）

---

## 目标

零 UI 角色归属：处理片段的 run 启动前，若项目未校准且历史存在题卡，用题卡原文与当前片段分段模糊匹配，命中 speaker = FDE，其余 = 客户侧；映射持久化 projects.speaker_map。

---

## 模块结构

```
src/shared/interview_domain.rs [改] calibrate_speakers 纯函数
src/worker/runner.rs           [改] Start 分支 interview 路径编排
```

---

## 核心定义

```rust
// shared/interview_domain.rs：校准纯函数（IO 在 runner 编排，本函数可单测）
pub struct SpeakerMap { pub fde: Vec<String>, pub customers: Vec<String> }

/// 题卡原文与片段分段的模糊匹配校准
/// - candidates: 当前片段全部分段 {speaker, text}
/// - card_text: 最近一张 ask 态题卡的 main + follow_ups 文本
/// 返回 None = 匹配失败（脱稿/无题卡），保持未校准
pub fn calibrate_speakers(card_text: &str, candidates: &[SegmentRef]) -> Option<SpeakerMap> {
    // 匹配算法（无 LLM，纯文本）：
    // 1. 对每个候选分段计算相似度 = 归一化最长公共子序列长度 / max(len(card), len(seg))
    //    （ASR 对照读原文有转写误差：数字/语气词/标点差异，阈值放宽到 0.45）
    // 2. 取相似度最高且过阈值的分段 speaker → fde
    // 3. 其余全部 speaker 标签（去重）→ customers
    // 4. 无任何分段过阈值 → None（prompt 推断兜底，见步骤 02 提示词第 4 条）
}

// runner.rs Start 分支 interview 路径（构造用户消息前编排）：
async fn ensure_speaker_calibration(deps, project_id, fragment) -> Option<SpeakerMap> {
    // 1. projects.speaker_map 非 None → 直接返回（已校准，校准只发生一次）
    // 2. 查历史最近一张 ask 态题卡（role=tool 倒序 + parse；无 → None）
    // 3. calibrate_speakers(题卡文本, fragment.segments)
    // 4. Some(map) → 写 projects.speaker_map 并返回
}

// 片段渲染时消费映射（render_fragment_turn 扩展，步骤 04 已留参数）：
// 已校准 → "客户经理(FDE)：" / "客户："；未校准 → 原样 "用户A："，提示词第 4 条兜底
```

---

## 调用关系

```
run_one(Start, interview)
  ├─ ensure_speaker_calibration(db, project, fragment)
  │     ├─ speaker_map 已有 → 跳过
  │     ├─ 最近 ask 题卡 + calibrate_speakers ──命中──► UPDATE projects.speaker_map
  │     └─ 未命中 → None（不写库，下个片段重试；提示词推断兜底）
  └─ render_fragment_turn(fragment, speaker_map) ──► 用户消息（角色标注）
```

---

## 设计要点

1. **校准时机在 run 前而非 ingest 时**：ingest 时题卡可能尚未产生（首片段），且校准需要题卡原文——run 启动前历史与当前片段齐备，是唯一信息完全的时点
2. **校准只发生一次**：speaker_map 一旦写入不再重算（ASR 说话人标签会话内稳定）；错标影响限当轮，一级交付录音复核最终兜底（ADR-018 决策 4）
3. **纯函数下沉 shared**：匹配算法与编排分离，`calibrate_speakers` 可用构造用例单测（命中/脱稿/多客户三场景）
4. **零 UI**：校准永远由第一个问题触发，PAD 不感知——FDE 照读题卡是产品设计行为，匹配天然可靠
