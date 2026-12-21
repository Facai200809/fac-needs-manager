# 步骤 02：审计 prompt 注入合法条目 ID 清单

> 文件：`src/agent/auditor.rs`
> 依赖：无（可与步骤 01 并行）
> 决策来源：ADR-019 决策 1 修订 + [ADR-015 修订记录 2026-12-14](../../../decisions/015-completeness-audit-ritual.md)

---

## 目标

审计模型引用不存在于当前基线的证据条目 ID（幻觉/旧版本残留）导致定稿失败——在 `build_audit_prompt` 显式下发当前基线合法条目 ID 清单，让守卫拦截从"必然死路"变为"可重审的模型错误"。

---

## 模块结构

```
src/agent/auditor.rs
├── run_audit(...)          [不改] 入口签名不变（runner 与 baseline_seal 工具共用）
└── build_audit_prompt(...) [改] 需求条目清单段追加"合法证据 ID 白名单"约束
```

---

## 核心定义

```rust
// build_audit_prompt 内：需求条目段已注入条目集（现状），在其后追加约束段（伪代码）
fn build_audit_prompt(/* 既有参数 */) -> String {
    // 既有：七维清单 + 判定规则 + 需求条目集 + 已闭合缺口
    // 新增（追加到条目段末尾）：
    //   "合法证据条目 ID 白名单（只能引用下列 ID，其余一律无效）：
    //    [{req_id_1}, {req_id_2}, ...]"
    //   "证据规则重申：产物登记不构成覆盖证据；引用白名单外 ID 将被校验拒绝并要求重审"
}
```

---

## 调用关系

```
baseline_seal 工具 / run_audit ──→ build_audit_prompt（注入白名单）
        │
        └──→ 模型产出审计 JSON ──→ 证据校验守卫（既有：ID 不存在则报错）
                                     └── 对话路径：报错作为 tool_result 回给模型 → 重审
```

---

## 设计要点

1. **白名单来源 = 审计时已查出的当前基线 requirements 行集**：`build_audit_prompt` 现有参数已包含条目数据，从行集提取 id 列表拼接，不新增查询。
2. **守卫不改**：证据 ID 校验（含"产物登记不构成覆盖证据"）保持现状——prompt 是减少触发概率，守卫是最后防线，双保险。
3. **run_audit 签名不变**：white list 由条目集内部推导，runner 与 baseline_seal 工具两条调用路径自动受益。
4. 实测幻觉案例（ID 69615056581824 表内无行）在白名单约束下模型无从引用，守卫兜底文案已提示重审。
