# 步骤 02：JobKind::Prototype 与 payload/DTO

> 文件：`src/shared/models/agent_run_job.rs` · `src/shared/schema/api.rs`
> 依赖：无（与步骤 01 并行）

---

## 目标

队列新增 prototype 任务类型，定义触发接口的入参/出参 DTO 与 payload 结构（含迭代占位字段）。

---

## 模块结构

```
src/shared/
├── models/agent_run_job.rs   [改] JobKind 加 Prototype 变体
└── schema/api.rs             [改] PrototypeGenerateIn / PrototypeGenerateAck
```

---

## 核心定义

```rust
// agent_run_job.rs
pub enum JobKind {
    Start,
    Resume,
    /// 会议纪要总结 job（ADR-017）
    Summarize,
    /// 产品原型生成 job（ADR-021）：payload { baselineId, instruction? }
    #[sea_orm(string_value = "prototype")]
    Prototype,
}

// api.rs（camelCase 对外）
/// POST /api/projects/{id}/prototype 入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrototypeGenerateIn {
    /// 目标基线；缺省 = 最新 sealed 基线
    pub baseline_id: Option<i64>,
    /// 迭代指令占位（ADR-021 §3.8）——v1 恒 None，有值语义 = 对既有原型增量修改
    pub instruction: Option<String>,
}

/// 202 响应
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrototypeGenerateAck {
    pub job_id: i64,
    pub baseline_id: i64,
}
```

worker 侧 payload 约定（gateway 入队时拼装）：

```json
{ "baselineId": 123, "instruction": null }
```

---

## 调用关系

```
gateway 步骤 03 ──入队──→ agent_run_jobs(kind=prototype, payload) ──claim──→ worker 步骤 06
```

---

## 设计要点

1. `instruction` 现在就进 payload 契约（恒 None）：将来对话迭代复用同一 job kind，不扩 schema
2. baselineId 冗余进 payload：run 完成收口登记需要目标基线，收口点从 payload 取，不再反查——入队时校验一次，运行期零查询歧义
3. JobKind match 各处（runner 分发、测试 enqueue helper）编译器强制补齐，逐处处理见步骤 06
