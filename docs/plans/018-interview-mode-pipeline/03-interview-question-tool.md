# 步骤 03：interview_question 工具——非挂起出题与题卡持久化

> 文件：`src/agent/tools/interview_question.rs`（新）、`src/shared/interview_domain.rs`（新）、`src/shared/events.rs`（改）
> 依赖：[步骤 02](./02-mode-assembly.md)（registry 装配）

---

## 目标

新工具 interview_question：`ask | listen | wrap_up` 三态非挂起出题，题卡 JSON 持久化为 tool_result（进对话历史），出题后发 NOTIFY 信号。

---

## 模块结构

```
src/agent/tools/interview_question.rs [新]
src/shared/interview_domain.rs        [新] QuestionCard 结构 + 解析/渲染纯函数
src/shared/events.rs                  [改] +EV_QUESTION_CARD
```

---

## 核心定义

```rust
// shared/interview_domain.rs：题卡结构（tool_result content 的 JSON 形态）
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionCard {
    /// 类型标记恒为 "question_card"——gateway 解析 role=tool 消息的识别键
    pub kind: String,                  // "question_card"
    /// ask=照读主问题；listen=暂无新问题；wrap_up=收敛结束卡（ADR-018 决策 7）
    pub status: QuestionCardStatus,
    /// 照读主问题（listen 态为空串；wrap_up 态为收尾确认文案）
    pub main: String,
    /// 备用问法（≤2，客户已覆盖时换着读）
    pub follow_ups: Vec<String>,
    pub created_at: i64,
}

pub enum QuestionCardStatus { Ask, Listen, WrapUp }

// 解析纯函数：role=tool 消息 content → 题卡（gateway SSE/GET 共用）
pub fn parse_question_card(content: &Json) -> Option<QuestionCard>;
// 出题工具内渲染用户消息中的片段文本（步骤 04 消费）
pub fn render_fragment_turn(fragment: &FragmentModel, speaker_map: Option<&Json>) -> String;

// agent/tools/interview_question.rs
pub struct InterviewQuestion;
impl Tool for InterviewQuestion {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "interview_question",
            description: "向客户经理提词卡出题。每轮只调一次：ask=出主问题（必填 main，\
                口语化+内嵌例子，follow_ups 备用问法≤2）；listen=暂无新问题（客户正讲到\
                关键处）；wrap_up=收敛结束卡——仅当七维均已覆盖或客户明示不适用、\
                且连续 3 轮无新信息、且已出过查漏题卡（『还有什么我该问没问的』）后允许。",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "status": {"type": "string", "enum": ["ask", "listen", "wrap_up"]},
                    "main": {"type": "string"},
                    "follow_ups": {"type": "array", "items": {"type": "string"}, "maxItems": 2}
                },
                "required": ["status"]
            }),
        }
    }
    // call：ask 态校验 main 非空；wrap_up 态校验 main 非空（收尾文案）；
    // 组装 QuestionCard → ToolResult::ok(serde_json::to_string(&card))
    // 成功后 notify_event(EV_QUESTION_CARD, {"messageId": …}) —— messageId 由谁填见调用关系
}
```

---

## 调用关系

```
LLM tool_call(interview_question)
  └─ Tool::call(args, ctx)
       ├─ 校验（main 非空等）── 失败 ToolResult::error 进对话纠偏
       ├─ QuestionCard → JSON ──► ToolResult::ok(json_str)
       │     └─ LoopEngine 常规写库：assistant ToolUse + tool ToolResult 成对消息
       │        （题卡持久化 = tool_result content，零新增写入路径，checkpoint 同事务）
       └─ notify_event(EV_QUESTION_CARD)   ← 拿 messageId 的方式：
             LoopEngine tool_sink 已有工具级通知通道（ThrottledNotifier::tool_sink），
             工具 call 返回后由 runner/LoopEngine 在 tool 消息落库点发 NOTIFY
             （payload {"messageId": <tool 消息 id>}；不在工具内部发，避免拿不到 id）
```

---

## 设计要点

1. **题卡 = tool_result content，不建新表、不加 ContentBlock 变体**（用户决策）：题卡天然进 checkpoint/历史（问答闭环靠历史——后续 run 重放历史时模型看到自己出过的全部题卡），且复用 LoopEngine 既有写库与配对防御，零新写入路径
2. **`kind: "question_card"` 是识别键**：gateway 从 role=tool 消息解析题卡时以 JSON 首字段判断，不依赖 tool_use_id 反查工具名（ContentBlock::ToolResult 无 name 字段）
3. **NOTIFY 在消息落库点发而非工具内**：工具层拿不到落库后的消息 id；SSE 信号允许丢（回放段 + GET 兜底），无需进 checkpoint 事务
4. **wrap_up 的判据在提示词与工具 description 双重约束**（ADR-018 决策 7），工具层不做七维覆盖计算（那是提示词层行为）——工具只做结构校验；收敛误判的兜底是人工否决回弹（题卡时间序权威）
