# 步骤 01：数据层——迁移与实体扩展

> 文件：`src/migration/`（新迁移）、`src/shared/models/{project,meeting_fragment,requirement_source,recording_chunk}.rs`
> 依赖：无

---

## 目标

落地 ADR-018 的全部存储变更：项目 mode 与说话人映射、片段时间轴与说话人标签、录音 chunk manifest、片段溯源枚举。

---

## 模块结构

```
src/migration/
└── m20261211_000018_interview_mode.rs   [新]
src/shared/models/
├── project.rs            [改] +mode +speaker_map
├── meeting_fragment.rs   [改] +start_sec +end_sec +segments
├── requirement_source.rs [改] SourceKind +Fragment
└── recording_chunk.rs    [新] 录音 chunk manifest
```

---

## 核心定义

```rust
// project.rs 新增列
pub struct Model {
    // ... 既有字段
    /// 管线模式（ADR-018）：questionnaire=问卷收集（默认）；interview=现场访谈
    pub mode: String,                // "questionnaire" | "interview"，TEXT NOT NULL DEFAULT 'questionnaire'
    /// ASR 说话人角色映射（首问校准产物，None=未校准）：
    /// {"fde": ["用户A"], "customers": ["用户B","用户C"]}
    pub speaker_map: Option<Json>,
}

// meeting_fragment.rs 新增列（questionnaire 模式保持 NULL）
pub struct Model {
    // ... 既有字段
    /// 片段起始秒（相对录音文件起点；interview 模式必填，溯源跳录音依据）
    pub start_sec: Option<i32>,
    /// 片段结束秒
    pub end_sec: Option<i32>,
    /// 说话人分段：[{"speaker":"用户A","start":12,"end":20,"text":"..."}]
    pub segments: Option<Json>,
}

// requirement_source.rs：SourceKind 新枚举值
#[sea_orm(string_value = "fragment")]
Fragment,   // ref_id = meeting_fragments.id（访谈片段），quote = 客户原话摘录

// recording_chunk.rs [新]：录音 chunk manifest（ADR-018 决策 3）
#[sea_orm(table_name = "recording_chunks")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub project_id: i64,
    /// 项目内 chunk 序号（1 起，顺序落盘）
    pub seq: i32,
    /// chunk 起始秒（相对录音起点）
    pub start_sec: i32,
    /// chunk 结束秒
    pub end_sec: i32,
    /// workspace 内相对路径（recordings/{seq:03}.webm），经 WorkspaceFs 读写
    pub file_path: String,
    pub created_at: i64,
}

// 迁移骨架（sea-orm，文件名时间戳续接现有迁移序列）
// 1. ALTER projects ADD mode TEXT NOT NULL DEFAULT 'questionnaire'
// 2. ALTER projects ADD speaker_map JSONB NULL
// 3. ALTER meeting_fragments ADD start_sec INT NULL / end_sec INT NULL / segments JSONB NULL
// 4. CREATE TABLE recording_chunks（列同实体）
// 5. 无需迁移 SourceKind（TEXT 列存字符串，新值零迁移）
```

---

## 调用关系

```
migration ──(bin 启动 Migrator::up 自动执行)──► 数据库
models ◄──── 03/04/05/06 各步骤读写
SourceKind::Fragment ──► requirement_domain 校验分支（见步骤 04 附带改动）
```

---

## 设计要点

1. **SourceKind 用 TEXT 列存字符串，新增枚举值零迁移**——只需扩展实体枚举 + requirement_domain 校验，历史数据不受影响
2. **片段时间列可空**：questionnaire 模式（ADR-017 既有流）不填，interview 模式必填——一张表服务两种模式，避免复制 seq 体系
3. **speaker_map 放 projects 而非独立表**：校准映射是项目级单值（一期一项目一场访谈），JSON 列最简
4. **recording_chunks.file_path 存 workspace 相对路径**：落盘仍经 WorkspaceFs（domain 红线 §2），表只做 manifest 查表跳转，不承担存储职责
