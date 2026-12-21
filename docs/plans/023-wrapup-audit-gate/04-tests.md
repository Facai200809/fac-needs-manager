# 步骤 04：闸门测试

> 文件：`src/test/agent/interview_question_tool.rs`（扩展现有文件）
> 依赖：步骤 01

---

## 目标

覆盖 wrap_up 审计闸门的四态行为与 ask/listen 直通路径，断言落库副作用（卡表 / 审计表）。

---

## 模块结构

```
src/test/agent/interview_question_tool.rs   [改] 追加闸门用例（现有结构校验/三态用例保留不动）
src/test/common/                            [复用] connect_test_db / test_resolver / MockProvider
src/test/worker/auditor_flow.rs             [参考件] 审计 mock JSON 契约与条目准备 helper 的现成写法
```

---

## 核心定义

harness 复用三件套（同 auditor_flow.rs L38 模式）：

```rust
// 活体库 + resolver override（MockProvider 走 resolver，审计与工具共用同一实例）
let db = connect_test_db().await;
let mock = Arc::new(MockProvider::new(vec![/* 审计 JSON 步骤 */]));
let llm = test_resolver(&db, mock).await;
// ToolContext 注入 db + llm + run_id（现有用例的无注入 context 只覆盖纯内存分支）

// 审计 mock 输出契约（auditor_flow.rs 同款）：
//   OpenGaps 版：dimensions 含 ≥1 个 partial/blank + gaps[{description, suggestion}]
//   AllClosed 版：七维全 closed + evidenceIds 引用真实条目 id
//   坏 JSON 版：非 JSON 文本（走 audit_with_retry 两次失败 → run_audit Err）
```

新增用例清单：

| 用例 | 准备 | 断言 |
|------|------|------|
| wrap_up 无注入 → 拒绝 | 纯内存 ctx（db/llm/run_id 均 None），args wrap_up | ToolResult error；卡表零新增 |
| wrap_up OpenGaps → 拒绝出卡 | test 库 + open 基线 + ≥1 条 requirement + mock 审计 JSON（含缺口） | error 文本含缺口 description 与"不允许出收尾卡"语义；卡表无 wrap_up 行；completeness_audits 落了 1 行 |
| wrap_up AllClosed → 落卡 | 同上但 mock 返回七维全 closed | ok；卡表新增 wrap_up 行，JSON id 回写表行 id |
| wrap_up 审计 Err → 拒绝 | mock 返回坏 JSON（两次解析失败） | error 含"审计执行失败"；卡表零新增 |
| wrap_up Skipped → 拒绝 | test 库但该基线条目为空 | error 含"条目为空/无法判定"语义；不落卡 |
| ask/listen 不触发审计 | 同 OpenGaps 环境，args ask / listen | ok 落卡；completeness_audits 零新增（闸门只对 wrap_up 生效） |

---

## 调用关系

```
用例 → InterviewQuestion::call(args, ctx)
         └─ wrap_up 分支 → auditor::run_audit → MockProvider（resolver override）
              └─ record_audit 落 completeness_audits + gap_items（真库断言点）
```

---

## 设计要点

1. **真库断言而非只看返回值**：闸门的核心副作用是"拒绝的卡不进表 + 审计记录照常落库"，两件事都必须查库断言，error 文本匹配只是辅助。
2. **mock 走 resolver override**：审计用项目默认模型 `resolve(None, None)`，MockProvider 必须经 test_resolver 装配才被审计者拿到（auditor_flow.rs 已验证该装配链，直接照搬）。
3. **AllClosed 用例的证据必须真实**：mock 审计 JSON 的 evidenceIds 引用准备阶段真实落库的条目 id——证据校验守卫会拒绝清单外 id，编造 id 会让用例走上"审计被拒"的错误分支。
4. **不测 baseline_seal**：闭合工具零改动，其内联审计已有 interview_seal_flow / baseline_seal_flow 覆盖，本步骤只守新闸门。
