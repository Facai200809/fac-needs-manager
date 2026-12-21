# 步骤 02：shared 审计领域服务 audit_domain

> 文件：`src/shared/audit_domain.rs`
> 依赖：[步骤 01](./01-audit-gap-models.md)（两实体）

---

## 目标

审计语义的**确定性部分**的唯一落点：七维常量、审计 JSON 证据规则校验（ADR-015 决策 3）、落库与缺口对账（决策 5）、gate 查询（ADR-014 收敛门禁的数据源）。提示词/审计者只负责"怎么判"，本模块负责"判完的合法性"与"判完之后发生什么"。

---

## 模块结构

```
src/shared/
├── audit_domain.rs        [增]
└── mod.rs                 [改] pub mod audit_domain;
src/test/shared/
└── audit_domain.rs        [增] 测试归口
```

---

## 核心定义

```rust
/// 七维清单（ADR-015 决策 2，静态通用件）
/// (key, 名称, 判定要点) —— key 同时是 dimensions JSON 与 gap_items.dimension 的取值
pub const AUDIT_DIMENSIONS: [(&str, &str, &str); 7] = [
    ("role_goal",    "角色与目标",   "每类使用者是谁、各要完成什么"),
    ("process_loop", "主流程闭环",   "端到端每步有条目覆盖"),
    ("data",         "数据与生命周期", "核心实体、来源、权限、保留/归档/删除"),
    ("identity",     "身份权限",     "账号、认证、找回、停用交接、可见范围"),
    ("integration",  "集成边界",     "外部对接与\"本期不做\"清单"),
    ("ops_basics",   "运营基础件",   "导入导出、通知待办、主数据配置、审计日志"),
    ("nfr_release",  "非功能与发布", "量化指标、兼容范围、验收口径、试点路径"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DimensionStatus { Closed, Partial, Blank }

/// 单维审计（parse 后的强类型形态）
pub struct DimensionAudit {
    pub key: &'static str,
    pub status: DimensionStatus,
    pub evidence_ids: Vec<i64>,
    pub gaps: Vec<GapDraft>,
}
pub struct GapDraft { pub description: String, pub suggestion: String }

#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("维度 key 非法: {0}")]      UnknownDimension(String),
    #[error("维度 {0} 状态非法: {1}")]  BadStatus(String, String),
    #[error("审计 JSON 解析失败: {0}")] Parse(String),
    #[error("数据库错误: {0}")]         Db(#[from] sea_orm::DbErr),
}

/// 证据规则确定性校验（ADR-015 决策 3 的可判定子集）：
/// 1. closed 且 evidence_ids 为空 → 强制降级 Partial（防印象打勾）
/// 2. status/key 白名单校验；dimension 数 ≠ 7 → Parse 错误（禁止跳维）
/// 注意：\"产物登记不构成覆盖证据\"靠 evidence_ids 必须是 requirement 条目 ID 校验——
/// 校验 evidence_ids 均存在于 requirements 表（挂该基线），否则拒绝整份审计
pub fn parse_audit_json(raw: &serde_json::Value) -> Result<Vec<DimensionAudit>, AuditError>;

/// 落库 + 缺口对账（单事务，domain-extra-rule §3 哲学）：
/// - 同基线旧 active 记录置 replaced
/// - 插入新记录（closed_count 汇总）
/// - gap 对账：新审计中已覆盖的 open/asking gap → closed(note=\"后续审计闭合\")；
///   新缺口 → insert open；仍在的 open gap 保持不动（不重置 asking）
/// 返回新审计记录 id
pub async fn record_audit(
    db: &sea_orm::DatabaseConnection,
    project_id: i64, baseline_id: Option<i64>,
    run_id: i64, batch: i32, turn: i32,
    dims: &[DimensionAudit], summary: &str,
) -> Result<i64, AuditError>;

/// 窗口②（ADR-014）：用户驳回/补充依据 → 缺口带依据闭合；
/// \"本期不做\"经此通道确认后记入边界清单（close_note 即依据原文）
pub async fn close_gap(db, gap_id: i64, note: &str) -> Result<(), AuditError>;

/// 问卷答案闭合：答卷提交路径调用（答案文本即 close_note），状态 asking → closed
pub async fn close_gap_by_answer(db, gap_id: i64, answer: &str) -> Result<(), AuditError>;

pub enum GateStatus {
    /// 七维全 closed 且无 open/asking gap
    AllClosed { audit_id: i64 },
    /// 有审计但存在未闭合缺口
    OpenGaps { audit_id: i64, gaps: Vec<gap_item::Model> },
    /// 该基线尚无 active 审计记录
    NoAudit,
}

/// 收敛门禁数据源：查 active 基线最新审计 + gap 状态
pub async fn gate_status(
    db: &sea_orm::DatabaseConnection, project_id: i64, baseline_id: i64,
) -> Result<GateStatus, AuditError>;

/// 执行者 digest（步骤 04 注入用）：最近审计 + open 缺口清单的人读文本
pub async fn audit_digest(db, project_id: i64) -> Result<Option<String>, AuditError>;
```

---

## 调用关系

```
步骤 03 auditor ──record_audit──► 本模块 ──► completeness_audit / gap_item
步骤 04 runner  ──audit_digest──► 本模块
009 计划 ask_user/seal ──gate_status──► 本模块
009 计划 audits 接口 ──close_gap──► 本模块
问卷答卷提交路径 ──close_gap_by_answer──► 本模块（缺口随答案闭合，对账在答卷侧完成）
```

---

## 设计要点

1. **证据规则的机器可校验子集归本模块**："closed 必须挂条目 ID""产物登记不构成证据"翻译为「closed ⇒ evidence_ids 非空 + 均为 requirements 行」——审计者编不出 ID 时自动降级 partial，不需要信任其自觉；"未提及一律 blank / 不做须用户明示"属于语义判断，归提示词 + 窗口②兜底，本模块不校验
2. **evidence_ids 必须能对上 requirements 表**：这一步同时封死"把 artifact id / 编造 id 塞进证据"两条逃逸路径
3. **对账不重置 asking**：用户已答一半的缺口如果新审计仍判 blank，保持 asking——答案在途，不重复发问
4. **gate 与 digest 只认 active 记录**：replaced 行不参与判定，避免旧审计残留放行/误导
5. **close_gap 不区分"驳回"与"不做"**：二者都是"用户依据闭合"，note 即依据；区别只在呈现层
6. 测试重点：parse 校验五条规则逐一用例、对账三态（新增/闭合/保持）、gate 三态、digest 格式稳定性
