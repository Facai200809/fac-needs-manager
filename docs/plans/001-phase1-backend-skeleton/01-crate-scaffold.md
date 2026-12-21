# 步骤 01：crate 骨架与配置加载

> 文件：`Cargo.toml`、`src/lib.rs`、`src/bin/gateway.rs`、`src/bin/worker.rs`、`src/shared/config.rs`
> 依赖：无

---

## 目标

建立单 crate 双 binary 骨架与统一配置加载，`cargo check` 通过。

---

## 模块结构

```
Cargo.toml                依赖集（对齐 fac-ai-rs Cargo.toml）
src/lib.rs                模块登记：shared / agent / gateway / worker / migration
src/bin/gateway.rs        网关入口
src/bin/worker.rs         工作进程入口
src/shared/mod.rs         shared 登记
src/shared/config.rs      配置加载（全 crate 唯一 env 读取点）
```

---

## 核心定义

```rust
// Cargo.toml 依赖集（摘）：axum(multipart) / tokio(full) / sea-orm(sqlx-postgres)
// sea-orm-migration / genai / serde / anyhow / thiserror / tracing(-subscriber)
// uuid(v4) / chrono(serde) / rs-snowflake / reqwest(rustls) / calamine / csv / docx-rs / pdf-extract

// src/lib.rs
pub mod shared;
pub mod agent;
pub mod gateway;
pub mod worker;
pub mod migration;
#[cfg(test)]
pub mod test;

// src/shared/config.rs
/// 全 crate 唯一环境变量读取点，其余模块禁止 std::env::var
pub struct AppConfig {
    pub database_url: String,
    pub workspace_root: PathBuf,        // 默认 ./workspace
    pub llm_api_key: String,            // v1 走 env；落库加密属后续阶段
    pub llm_model: String,
    pub worker_concurrency: usize,      // 默认 4
    pub poll_interval_ms: u64,          // 队列轮询间隔，默认 500
    pub gateway_bind: String,           // 默认 0.0.0.0:8080
}

impl AppConfig {
    /// 读 env → 填默认值 → 必填项校验（缺 database_url / llm_api_key 即报错）
    pub fn load() -> anyhow::Result<Self> { /* ... */ }
}
```

bin 入口仅做装配（无业务逻辑）：

```rust
// src/bin/worker.rs
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = AppConfig::load()?;
    /* 初始化 tracing → 连接 DB → 启动消费循环（步骤 07 填充） */
}

// src/bin/gateway.rs
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = AppConfig::load()?;
    /* 初始化 tracing → 连接 DB → 装配路由（步骤 08 填充） → axum::serve */
}
```

---

## 调用关系

```
bin/gateway ─┐
bin/worker  ─┤→ shared::config::AppConfig::load()
             └→ （后续步骤在此装配点接入各自模块）
```

---

## 设计要点

1. **依赖集对齐 fac-ai-rs**：sea-orm 2.0 / genai 等版本与源仓一致，核心文件拷贝时避免版本漂移编译错
2. **AppConfig 是唯一 env 读取点**：落实 coding-rule §5（其他模块禁 `std::env::var`），复用现有变量来源、不新增零散变量
3. **bin 入口零业务**：装配点集中，后续步骤只填充装配段，不动入口结构

---

## 测试清单（src/test/shared/）

- `config_load.rs`：必填缺失报错 / 默认值填充 / 全量 env 正确读入
