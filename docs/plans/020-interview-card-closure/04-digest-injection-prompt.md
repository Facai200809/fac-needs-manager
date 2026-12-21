# 步骤 04：未闭合题卡摘要注入 + 提示词改写

> 文件：`src/worker/runner.rs`
> 依赖：[步骤 02](./02-card-domain-dto.md)、[步骤 03](./03-interview-answer-tool.md)

---

## 目标

interview 模式 Start run 注入未闭合题卡摘要（问卷摘要同款通道），引导模型闭合；系统提示词与工具 description 废除「每轮重发完整队列」约束。

---

## 核心定义

```rust
// worker/runner.rs 新增（与 questionnaire::summarize_open_rounds 同风格）：
/// 聚合未闭合题卡（status=ask，按 id 升序）。格式：
/// 【未闭合题卡】
/// - （cardId=6858…）main 文本
/// 无未闭合卡返回 None。
async fn interview_open_cards_digest(db, project_id) -> anyhow::Result<Option<String>> { /* ... */ }
```

注入点（Start 分支，现 L336-337）：

```rust
let (digest, audit_dig, registry) = if mode == MODE_INTERVIEW {
    let card_dig = interview_open_cards_digest(&deps.db, project_id).await?;
    (card_dig, None, ToolRegistry::interview())
} else { /* questionnaire 既有路径零改动 */ };
```

build_session interview 分支（现 L934-935）改为追加注入（同 questionnaire digest 拼接风格）：

```rust
let mut system_prompt = INTERVIEW_SYSTEM_PROMPT.to_string();
if let Some(digest) = prior_answers_digest {
    system_prompt.push_str(&format!(
        "\n\n以下是本项目尚未闭合的题卡（避免重复出卡）：\n{digest}\n\
         这些是还没闭合的问题——若最新输入已能回答其中某些，调用 interview_answer 闭合（附答案摘要）；\
         不能回答的保留，只需出新问题卡或 listen。"
    ));
}
```

INTERVIEW_SYSTEM_PROMPT 第 2 节改写（删除"每轮必须重发完整队列……"整段）：

```text
2. 出题：新问题用 interview_question 出卡（一张卡一个 main，一轮可多张）；
   上下文注入的未闭合题卡由 interview_answer 负责闭合，已闭合的卡不要重出；
   队列空且无新问题时出 listen 卡。问题口语化浅白，题干措辞一律取材于本项目
   已采集的上下文，禁止套用模板例句或编造行业例子。follow_ups 备用问法≤2。
   客户经理会自主从队列中挑问题照读，出题节奏跟随对话内容，不要催促或预设回答节奏。
```

interview_question description 改写（同向收缩，闭合规制交给 interview_answer 的 description）：

```text
"出访谈题卡。每张卡一个问题（main 必填，口语化，取材本项目上下文、禁止模板例句；\
业务事实题可开放问，方案设计题必须提案-确认式设问——给出具体默认方案问\
『这样您能接受吗』，不把设计决策抛给客户；follow_ups 备用问法≤2）；\
一轮内可多次调用、每次出一张卡；已闭合的卡不要重出，无新问题时出 listen 卡。\
wrap_up=收敛结束卡——仅当七维均已覆盖或客户明示不适用、且连续 3 轮无新信息、\
且已出过查漏题卡后允许。"
```

---

## 调用关系

```
Start job → runner::run
  ├── interview_open_cards_digest(db, project_id)   // 查 status=ask 行
  ├── build_session(..., digest, None)              // interview 分支拼进 system prompt
  └── engine.run ──> 模型按摘要调 interview_answer / interview_question
```

---

## 设计要点

1. **摘要只注入 Start**：Resume 的答案已在 tool_result 里（与问卷 Q3 决策一致），短 run 场景 Resume 极少。
2. **只注入 ask 卡**：listen 卡无问题内容、wrap_up 不是问题；answered 卡注入会让模型重复闭合报错。
3. **引导语与 questionnaire_answer 注入文案同款措辞**：模型已在这套规则上长期稳定运行，不发明新话术。
4. **废除重发语义后旧卡不再靠复述存活**：队列存活 = 表状态，模型心智模型收敛为两条规则（能答则闭合、有新问题出卡）。
