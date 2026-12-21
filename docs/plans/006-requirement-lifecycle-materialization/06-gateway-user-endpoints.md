# 步骤 06：Gateway 用户端点 + SSE 事件

> 文件：`src/gateway/api/requirements.rs`、`src/gateway/mod.rs`、`src/shared/events.rs`
> 依赖：[04](./04-requirement-domain-user-ops.md)（领域入口）；与 [05](./05-agent-tools-alignment.md) 无依赖，可并行

---

## 目标

新增用户侧确认/回退/废弃三个动作端点与"已废弃"筛选参数；SSE 推送 requirement_updated 事件驱动看板与提示卡即时刷新。

---

## 模块结构

```
src/gateway/
├── api/requirements.rs   ← 三个 action handler + list view 参数
├── mod.rs                ← 路由注册（L47-67 现有 requirements 段扩展）
src/shared/
└── events.rs             ← EV_REQUIREMENT_UPDATED 常量 + payload
```

---

## 核心定义

```rust
// ── 路由（挂载点沿用 /api/projects/{id}/requirements 前缀）──
// POST /api/projects/{id}/requirements/{rid}/confirm    → user_confirm
// POST /api/projects/{id}/requirements/{rid}/rollback   → user_rollback
// POST /api/projects/{id}/requirements/{rid}/retire     → user_retire（body 必填 rationale）
// GET  /api/projects/{id}/requirements?view=retired     → 已废弃筛选（缺省 Active）

// ── handler 语义 ──
async fn confirm_requirement(...) -> Result<Json<RequirementOut>> {
    // user_confirm → 200 RequirementOut
    // UserOpError::NoOpenBaseline → 409 { reason: "no_open_baseline" }（前端据此置灰/提示开新周期）
    // NotFound → 404
    // 成功 → NOTIFY requirement_updated（best-effort，与 seal/登记同哲学：生效优先，通知失败不回滚）
}
// rollback：NotConfirmed → 409；retire：RationaleRequired → 400
// 三端点统一：成功后 NOTIFY EV_REQUIREMENT_UPDATED

// ── events.rs ──
pub const EV_REQUIREMENT_UPDATED: &str = "requirement_updated";
// payload { requirementId, originId, status, version, baselineId }
// SSE 白名单登记（gateway/sse.rs），前端看板/提示卡订阅
```

---

## 调用关系

```
frontend ──POST confirm/rollback/retire──► gateway::api::requirements ──► requirement_domain::user_*
                                                              │
SSE stream ◄──NOTIFY requirement_updated── shared::events ◄───┘
frontend 看板/提示卡 ◄──SSE event
```

---

## 设计要点

1. **动作端点而非 PATCH status**：确认/回退/废弃是三个有独立守卫与副作用的业务动作，不是字段编辑——独立端点让 409/404/400 语义各自精确，也让"确认权在人"在接口面上可见（不存在通用改状态通道）。
2. **NoOpenBaseline 返回 409 而非 403**：不是权限问题而是周期状态问题，前端需要据此渲染"开新变更周期"引导而非报权限错误。
3. **幂等确认**：confirm 对已 confirmed 条目经 transition 幂等放行返回 200——前端双击/竞态无副作用。
4. **SSE payload 带 originId**：提示卡与看板刷新按条目定位；未来跨周期演进视图（同 origin 多行）可直接复用。
