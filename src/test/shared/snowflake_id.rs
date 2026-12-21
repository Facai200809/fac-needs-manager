//! snowflake_id：53 位 JS 安全雪花 ID 生成器
//!
//! 覆盖目标: src::shared::models::base::next_id
//!
//! 背景：前端 TS number 是 f64，整数精度上限 2^53-1；标准 64 位 Twitter 雪花
//! 布局的 ID 经 JSON.parse 会精度丢失。这里验证生成器满足 53 位约束。

use crate::shared::models::base::next_id;

/// JS 最大安全整数
const MAX_SAFE: i64 = (1 << 53) - 1;

#[test]
fn generated_ids_fit_js_safe_range() {
    for _ in 0..1000 {
        let id = next_id();
        assert!(id > 0, "ID 应为正数，实际 {id}");
        assert!(id <= MAX_SAFE, "ID {id} 超出 JS Number.MAX_SAFE_INTEGER");
    }
}

#[test]
fn generated_ids_are_unique_across_burst() {
    // 连发 1000 个（远超单毫秒序列上限 256 的 1/4，跨毫秒路径也覆盖）
    let mut seen = std::collections::HashSet::with_capacity(1000);
    for _ in 0..1000 {
        assert!(seen.insert(next_id()), "突发生成出现重复 ID");
    }
}

#[test]
fn generated_ids_are_monotonic() {
    let mut prev = 0;
    for _ in 0..100 {
        let id = next_id();
        assert!(id > prev, "同进程内 ID 应严格递增（时间戳左移保证）");
        prev = id;
    }
}
