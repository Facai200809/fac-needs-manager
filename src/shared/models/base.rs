//! 实体公共列工具：JS 安全的 53 位雪花 ID 与毫秒时间戳
//!
//! 为什么不用标准 64 位 Twitter 雪花布局：前端 TS 的 number 是 f64，
//! 整数精度上限 2^53-1（Number.MAX_SAFE_INTEGER ≈ 9.0e15），标准布局
//! 产出的 ID（≈7.5e18）经 JSON.parse 会精度丢失、前端比对/去重全部失真。
//! 布局收紧为 53 位（恒正，符号位不用）：
//!
//! ```text
//! 41 位毫秒（自 2026-01-01Z 纪元，约 69 年余量）
//! + 4 位进程标签（16 个进程槽位）
//! + 8 位序列（每毫秒每进程 256 个）
//! ```
//!
//! gateway / worker 双进程共用同一 machine/node 配置（config.toml 单份），
//! 进程标签额外混入进程随机熵区分，避免同毫秒同序列碰撞。

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// 自定义纪元：2026-01-01T00:00:00Z（毫秒）
const EPOCH_MILLIS: i64 = 1_780_224_000_000;
/// 进程标签位宽
const TAG_BITS: u32 = 4;
/// 序列位宽（每毫秒每进程 256 个，v1 调试规模足够）
const SEQ_BITS: u32 = 8;
const SEQ_MAX: u16 = (1 << SEQ_BITS) - 1;
const TAG_MASK: u64 = (1 << TAG_BITS) - 1;

struct IdState {
    tag: u64,
    last_ms: i64,
    seq: u16,
}

static ID_STATE: OnceLock<Mutex<IdState>> = OnceLock::new();

/// 进程随机熵 → 4 位标签（同机多进程各异的概率 15/16，
/// 叠加配置 machine/node 异或后进一步分散）
fn derive_tag(machine_id: i32, node_id: i32) -> u64 {
    let entropy = RandomState::new().build_hasher().finish();
    ((machine_id as u64) ^ (node_id as u64) ^ entropy) & TAG_MASK
}

/// 初始化雪花 ID 生成器（bin 入口调用一次；machine_id / node_id 沿用配置语义）
pub fn init_snowflake(machine_id: i32, node_id: i32) {
    let state = IdState {
        tag: derive_tag(machine_id, node_id),
        last_ms: 0,
        seq: 0,
    };
    let _ = ID_STATE.set(Mutex::new(state));
}

/// 生成全局唯一雪花 ID（≤ 2^53-1，JSON 对前端 TS number 精度安全）
pub fn next_id() -> i64 {
    let mut st = ID_STATE
        .get_or_init(|| {
            // 测试等未走 bin 入口的场景：默认配置 (0, 1) 派生标签
            Mutex::new(IdState {
                tag: derive_tag(0, 1),
                last_ms: 0,
                seq: 0,
            })
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let mut now = now_millis() - EPOCH_MILLIS;
    if now < 0 {
        // 时钟早于纪元（误配系统时间）：夹到 0，保证 ID 非负且不超 53 位
        now = 0;
    }
    if now > st.last_ms {
        st.last_ms = now;
        st.seq = 0;
    } else {
        // 同毫秒（含时钟回拨：按同毫秒继续消耗序列）
        st.seq += 1;
        if st.seq > SEQ_MAX {
            // 当前毫秒序列耗尽：等待下一毫秒
            while now_millis() - EPOCH_MILLIS <= st.last_ms {
                std::thread::sleep(Duration::from_millis(1));
            }
            st.last_ms = now_millis() - EPOCH_MILLIS;
            st.seq = 0;
        }
    }

    (st.last_ms << (TAG_BITS + SEQ_BITS)) | ((st.tag << SEQ_BITS) as i64) | (st.seq as i64)
}

/// 当前毫秒时间戳（对齐实体 created_at / updated_at 列语义）
pub fn now_millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
