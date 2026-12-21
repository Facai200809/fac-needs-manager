# 步骤 2：翻译者执行体（agent 层新模块）

> 文件：`src/agent/translator.rs`、`src/agent/mod.rs`、`src/shared/config.rs`
> 依赖：无（可与步骤 1 并行）

---

## 目标

新建独立上下文的题面人话化执行体：输入专业题面 + 上下文摘要，输出结构化人话版题面；纯代码结构校验，两次重试失败回退原版（返回 None 而非 Err）。

---

## 模块结构

```
src/agent/
├── mod.rs            ← pub mod translator;
└── translator.rs     ← 翻译者（仿 auditor.rs 全套模式）
src/shared/config.rs  ← LlmConfig 加 translator-model 可选项
```

---

## 核心定义

```rust
//! translator.rs
//! 翻译者（ADR-016）：ask_user 出卷边界的题面人话化执行体。
//! 独立上下文由函数签名保证：不接会话历史，只接题面 + 摘要。
//! 归 agent 层：调用方是 runner（worker→agent 合法）；gateway 永不触本模块。

/// 单题翻译结果（与输入题面按下标一一对应，key 原样回传）
#[derive(Debug, Clone)]
pub struct TranslatedQuestion {
    pub key: String,
    pub display_text: String,
    /// 与原版 options 前缀下标对齐；末尾可附加一项「你帮我定」逃生选项
    /// （仅原题有选项时允许附加；无选项题返回 None 表示仅翻译题面）
    pub display_options: Option<Vec<String>>,
}

/// 翻译输入题面（与 worker::questionnaire::QuestionDraft 同构，避免 worker→agent
/// 反向依赖：translator 定义自己的输入类型，runner 侧转换）
pub struct SourceQuestion {
    pub key: String,
    pub text: String,
    pub options: Option<Vec<String>>,
}

/// 翻译入口。返回 None = 翻译层整体失败（重试耗尽/LLM 故障），调用方回退原版；
/// 返回 Some = 全部题已通过结构校验。禁止半数成功半数回退（一致性）。
pub async fn translate_questions(
    llm: &LlmResolver,
    translator_model: Option<&str>,   // config [llm] translator-model；None=默认模型
    context_digest: &str,             // run 摘要 + 出卷意图（ADR-016 决策 5）
    questions: &[SourceQuestion],
) -> anyhow::Result<Option<Vec<TranslatedQuestion>>>;

// 内部（全部仿 auditor.rs）：
//   build_translate_prompt(questions, context_digest) -> String
//     人话化规范：决策确认型句式（"X 需要吗 / 够不够 / 行不行"）；禁止裸用术语
//     （内网/私有化/迁移/持久化等），必须用时跟一句生活化括号注解；场景化提问；
//     有选项题可在选项末尾追加「你帮我定」；不增删题、不改选项数量与顺序
//   call_once(provider, prompt) -> String        // 累积 TextDelta 到 End
//   extract_json_object(text) -> &str            // 容忍 markdown fence
//   validate(&out, &questions) -> Result<(), String>
//     纯代码结构校验：题数/key 顺序一致；display_text 非空；
//     display_options 长度 == 原版长度 或 == 原版长度+1（逃生选项仅限有选项题）；
//     选项逐项非空
//   translate_with_retry(...)  // 2 次，把校验错误附回重问；耗尽 → Ok(None)
```

config.rs LlmConfig 追加：

```rust
/// 翻译者模型名（可选；缺省用默认模型。指名 DB llm_models 表登记行）
#[serde(default)]
pub translator_model: Option<String>,
```

---

## 调用关系

```
runner（步骤 3）→ translator::translate_questions
                     ├→ LlmResolver::resolve(None, translator_model)
                     ├→ call_once → 结构校验 →（失败带错误重试 ×2）
                     └→ Ok(Some(vec)) / Ok(None)   // Err 仅保留给调用环境故障
```

---

## 设计要点

1. 仿 auditor.rs 的独立上下文模式：签名上就没有"历史"参数，翻译独立性是结构保证；LLM 调用体（call_once / extract_json_object / retry 骨架）直接对标 auditor 已有实现，只换 prompt 与校验器，不复制粘贴变体
2. 失败语义与审计者相反：审计失败要可见（gate 拦定稿），翻译失败要隐形（回退原版继续出卷）——降门槛是增强层，宁可不降不能挂死（ADR-016 决策 2）
3. 校验器只保形不保义：保形（题数/下标对齐）交给纯代码，保义交给 prompt 与实测迭代——校验不过即整体回退，禁止部分成功造成题面错位
4. 「你帮我定」逃生选项允许为 display_options 尾项（超出原版下标范围），提交侧映射规则天然把它按原话透传给主 Agent（步骤 4 消费），无需特殊分支
5. 配置走 config.toml [llm] 段复用现有 LlmConfig（零新增环境变量）；模型名指向 llm_models 表登记行，解析失败在翻译时返回 None 回退，不做启动期强校验
