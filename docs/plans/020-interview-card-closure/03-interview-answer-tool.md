# 步骤 03：interview_answer 闭合工具 + 出卡写表 + NOTIFY 改造

> 文件：`src/agent/tools/interview_answer.rs`（新）、`src/agent/tools/interview_question.rs`、`src/agent/tools/mod.rs`、`src/agent/loop_engine.rs`
> 依赖：[步骤 01](./01-card-table-migration.md)、[步骤 02](./02-card-domain-dto.md)

---

## 目标

新增闭合工具 `interview_answer`（问卷 questionnaire_answer 同款）；`interview_question` 出卡同步写表；LoopEngine 落库点回填卡行 message_id 并在 NOTIFY payload 增 cardId。

---

## 核心定义

```rust
// src/agent/tools/interview_answer.rs（同 questionnaire_answer.rs 风格）
pub struct InterviewAnswer;

impl Tool for InterviewAnswer {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "interview_answer".to_string(),
            description: "闭合未回答的题卡。当最新片段已能回答上下文注入的某张未闭合题卡时调用；\
                answer 为答案摘要，必填非空、须来自输入内容，不得臆造；闭合不可撤销。"
                .to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "answers": {
                        "type": "array", "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "cardId": { "type": "integer" },
                                "answer": { "type": "string" }
                            },
                            "required": ["cardId", "answer"]
                        }
                    }
                },
                "required": ["answers"]
            }),
        }
    }
    // call 流程：
    // 1. ctx.db() / ctx.run_id()（与 questionnaire_answer 相同防御）
    // 2. 逐项解析（cardId 整数 + answer 非空，空则整批 error）
    // 3. 逐张：find_by_id + project_id 过滤 → None = error"题卡不存在"
    //    status != Ask → error"该卡不可闭合（listen/wrap_up/已闭合）"
    //    合法 → ActiveModel 更新 status=Answered + answer_summary + answered_at
    // 4. 每张闭合后 notify_event(EV_QUESTION_CARD, {cardId, messageId})
    // 5. ok("已闭合 N 张；剩余 M 张未闭合")——剩余数 = 项目内 status=ask 行数
}
```

```rust
// src/agent/tools/interview_question.rs call() 增写表：
// 1. ctx.db()（interview 模式必注入，纯内存测试改走 mock/db 缺省 error）
// 2. 构造卡行 ActiveModel：id=next_id(), project_id=ctx.project_id, message_id=None,
//    batch=ctx.batch（ToolContext 需补 batch 字段或经 run_id 查；取值方式实现时定）,
//    status, main, follow_ups=json!(follow_ups), created_at=now_millis()
// 3. insert → card.id = 行 id → QuestionCard JSON 带上 id → ToolResult::ok(json_str)
// description 同步改写（废除"每轮须重发完整队列"）：见步骤 04
```

```rust
// src/agent/tools/mod.rs ToolRegistry::interview() 增：
Arc::new(interview_answer::InterviewAnswer),
```

```rust
// src/agent/loop_engine.rs persist() 题卡分支（现 L515-532）：
// parse_question_card 命中后：
//   if card.id > 0 → UPDATE interview_question_cards SET message_id = <消息id> WHERE id = card.id
//   NOTIFY payload: json!({ "cardId": card.id, "messageId": id })
```

---

## 调用关系

```
run 内模型决策
  ├── interview_question.call ──> insert 卡行 ──> tool_result JSON{id,...} ──> LoopEngine.persist
  │                                                        └── UPDATE 行.message_id + NOTIFY{cardId,messageId}
  └── interview_answer.call ──> UPDATE 行(status=answered, answer_summary) ──> NOTIFY{cardId,messageId}
                                                              └── gateway sse.rs 重查行 → 推整卡 DTO
```

---

## 设计要点

1. **问卷同款终态拒绝对模型友好**：不可闭合原因直接进 error 文本（哪张卡、什么状态），模型可自行换目标——不加前置查询工具。
2. **写表在工具层、NOTIFY 在落库点**：与问卷（close_items 工具层写 + NOTIFY）分工一致；message_id 回填放落库点是唯一知道消息 id 的位置，UPDATE 与 NOTIFY 顺序保证 gateway 重查时行已带 message_id。
3. **闭合无独立消息**：interview_answer 只 UPDATE 表 + NOTIFY，不产新消息——checkpoint 历史不受污染，run 正常收口。
4. **batch 字段溯源**：卡行记发出 run 的 batch，供一级交付对照溯源；ToolContext 缺字段时在 ctx 上补（ LoopEngine 组装 ctx 处已持 batch）。
