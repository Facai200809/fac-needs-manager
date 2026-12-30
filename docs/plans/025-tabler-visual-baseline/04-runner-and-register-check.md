# 步骤 04：runner 装配点与登记搬运适配核对

> 文件：`src/worker/runner.rs`、`src/shared/artifact_domain.rs`（只核对，预期近零改动）
> 依赖：[步骤 02](./02-seed-embedding-and-write.md)（可并行：[步骤 03](./03-system-prompt-rewrite.md)）

---

## 目标

核对 run_prototype_job 装配链与 register_prototype 搬运逻辑对新种子结构的适配性；仅补必要调用（write_assets），其余确认零改动。

---

## 核心定义（runner 侧唯一预期改动点）

```rust
// run_prototype_job 步骤 4（种子落盘）扩展为两步：
// 旧：
let seeds_dir = prototype_prompt::write_seeds(&ws).await?;
// 新：
prototype_prompt::write_assets(&ws).await?;                      // 资产直落 assets/
let seeds_dir = prototype_prompt::write_seeds(&ws).await?;       // 骨架落 _seeds/
```

---

## 调用关系（核对清单，逐条确认现状行为）

```
run_prototype_job
  1. collect_inputs        ← 不动（PRD 全文 + 索引装配与种子无关）
  2. write_assets/write_seeds ← 补 write_assets 调用（唯一代码改动）
  3. Session + LoopEngine  ← 不动（system_prompt 经 config 注入，KICKOFF 已在位）
  4. register_prototype    ← 核对两点：
     ① prototype_work/ 整体搬运（含 assets/）→ artifacts/prototype/baseline{n}/
     ② _seeds/ 排除搬运的现状行为保留（骨架不进产物目录）
```

---

## 设计要点

1. **搬运是目录级的，assets 天然随行**：`register_prototype` 按目录整体搬运 + 覆盖先清子目录，`prototype_work/assets/` 无需任何特判即进产物目录——产物自包含，预览链路（/artifacts/{aid}/preview）零改动
2. **产物体积增量可控**：每基线产物目录 +~1.08MB（assets 唯一一份），workspace 磁盘无压力；不做跨基线去重（KISS，基线产物本就该自包含快照）
3. **若核对发现搬运排除清单误伤 assets/ 或未排除 _seeds/**：以最小改动修正 artifact_domain，并在本步骤记录 diff，不许顺手重构
