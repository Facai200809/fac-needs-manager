# 步骤 02：gateway 审计接口（窗口②呈现与驳回）

> 文件：`src/gateway/api/audits.rs`、`src/shared/schema/api.rs`
> 依赖：[008/02-audit-domain](../008-elicitation-audit-ritual/02-audit-domain.md)（可与 009/01 并行）

---

## 目标

窗口②（ADR-014：审计结论用户可复核驳回）的接口面：审计列表/详情查询 + 缺口带依据闭合。前端审计卡/驳回 UI 归前端计划（不入自检），本期接口先行。

---

## 模块结构

```
src/gateway/api/audits.rs     [增]
src/gateway/api/mod.rs        [改] 路由注册
src/shared/schema/api.rs      [改] DTO
src/test/gateway/audits_api.rs [增]
```

---

## 核心定义

```rust
// DTO（camelCase，serde rename_all 既有约定）
pub struct AuditDto {
    pub id: i64, pub baseline_id: Option<i64>,
    pub batch: i32, pub turn: i32,
    pub closed_count: i32,
    pub dimensions: Vec<DimensionAuditDto>,   // 反序列化 dimensions JSON
    pub summary: Option<String>,
    pub status: String,                        // active / replaced
    pub created_at: i64,
}
pub struct DimensionAuditDto {
    pub key: String, pub name: String,         // name 从 AUDIT_DIMENSIONS 映射（前端直用）
    pub status: String, pub evidence_ids: Vec<i64>,
    pub gaps: Vec<GapDto>,
}
pub struct GapDto { pub id: i64, pub dimension: String, pub description: String,
                     pub suggestion: String, pub status: String,
                     pub close_note: Option<String> }

// 路由（与既有 api 风格一致）：
GET  /api/projects/:id/audits            // 列表（含 replaced 历史），默认倒序
GET  /api/projects/:id/audits/:audit_id  // 详情
POST /api/projects/:id/gaps/:gap_id/close  // 窗口②驳回闭合，body { note: String }
```

close 端点：note 必填非空（驳回必须带依据，ADR-014 窗口②语义）；转 `audit_domain::close_gap`；gap 不属于该项目 → 404；已 closed → 幂等返回 200。

---

## 调用关系

```
前端审计卡 ──GET audits──► audits.rs ──► audit_domain（latest + 列表查询）
前端驳回按钮 ──POST close──► audits.rs ──► audit_domain::close_gap
                                              └─► gate_status 随之变化（下次定稿生效）
```

---

## 设计要点

1. **驳回即 close_gap，不引入"驳回"独立状态**：ADR-014 窗口②语义是"对应维度带依据闭合"——用户判定审计判 blank 有误（其实已覆盖）或"本期不做"成立，结果都是缺口不再阻塞 gate；区分只在 close_note 内容与前端文案
2. **dimension name 服务端映射**：key→中文名映射只在 shared 常量一处，前端零拷贝
3. **列表含 replaced 历史**：审计演化可追溯（哪轮发现了什么），与 ADR-015"审计记录是溯源资产"一致
4. **不加 gap 事件**：close 后前端经既有拉取/下次审计事件刷新即可，v1 不扩 SSE 面
5. 测试：三接口正常路径 + 跨项目 404 + 空 note 400 + 幂等 close + gate 联动（close 后 gate_status 转 AllClosed）
