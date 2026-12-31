//! prototype 管线输入装配（ADR-021/024）：sealed 基线产物/条目 → 系统提示词。
//!
//! 输入装配规则（用户决议）：PRD 全文直接拼入系统提示词，其余四产物与需求条目
//! 只注入索引（类型/展示名/相对路径、条目 id/标题/故事一句话），详情由模型经
//! workspace_files read 按需读取——上下文被索引钉死，不随产物篇幅膨胀。
//!
//! 组装方法论（视觉基座 = devl+coss 全预装脚手架，ADR-024）：
//! ① 先读 registry-index.json 与两个示例页掌握组装范式（零成本熟悉期）
//! ② 先蓝图后页面（blueprint.md 落盘）③ 覆盖矩阵全覆盖、缺口显式声明
//! ④ 逐页从最相近 screen/block 派生组装，每完成一批调 prototype_build 验证。
//! 脚手架由 worker 直落 prototype_work/（worker::scaffold::install_scaffold，
//! 模型只读不装）；落笔 prototype_work/（登记搬运由 worker 收口）。

use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};

use crate::shared::models::artifact::{self, ArtifactType};
use crate::shared::models::requirement::{Column as ReqColumn, Entity as ReqEntity};
use crate::shared::workspace_fs::WorkspaceFs;

/// 模型落笔目录（workspace 内相对路径；登记收口由 worker 搬运该目录）
pub const PROTOTYPE_WORK_DIR: &str = "prototype_work";

/// 开工用户消息：GLM/Zai 要求 messages 至少含一条 user 消息（system-only 报 1214），
/// 且首轮指令显式化不依赖模型对系统提示词的自觉
pub const KICKOFF_PROMPT: &str = "请开始执行：先读脚手架 registry-index.json 与示例页 \
（src/pages/index/、src/pages/list/）熟悉组装范式，落盘 blueprint.md，再逐页组装 \
（从最相近 screen/block 派生只改内容），每完成一批调 prototype_build 验证，\
全部通过后输出一句话总结收口。";

/// 输入采集产物（runner 传入系统提示词装配）
#[derive(Debug, Clone)]
pub struct PrototypeInputs {
    /// PRD 产物文件全文（已读盘）
    pub prd_markdown: String,
    /// 其余四产物索引
    pub artifact_index: Vec<ArtifactIndexEntry>,
    /// baselined 未删条目索引
    pub requirement_index: Vec<RequirementIndexEntry>,
}

/// 产物索引项（详情模型按 relative_path workspace_files read）
#[derive(Debug, Clone)]
pub struct ArtifactIndexEntry {
    /// 中文类型名
    pub artifact_type_label: &'static str,
    pub file_name: String,
    /// workspace 内相对路径，模型 read 用
    pub relative_path: String,
}

/// 需求条目索引项（用户故事一句话）
#[derive(Debug, Clone)]
pub struct RequirementIndexEntry {
    pub id: i64,
    pub title: String,
    pub story: String,
}

/// 采集：db 查该 sealed 基线五产物登记行 + baselined 未删条目；WorkspaceFs 读 PRD 全文。
/// PRD 文件缺失 → Err（sealed 基线五类齐全是 seal 守卫保证的，缺失属数据异常，fail-fast）
pub async fn collect_inputs(
    db: &DatabaseConnection,
    ws: &WorkspaceFs,
    baseline_id: i64,
) -> anyhow::Result<PrototypeInputs> {
    // 五产物登记行（本基线）
    let artifacts = artifact::Entity::find()
        .filter(artifact::Column::BaselineId.eq(baseline_id))
        .all(db)
        .await?;
    let Some(prd) = artifacts
        .iter()
        .find(|a| a.artifact_type == ArtifactType::Prd)
    else {
        anyhow::bail!("sealed 基线 {baseline_id} 缺少 PRD 产物登记行（数据异常）");
    };
    let prd_bytes = ws
        .read(&prd.relative_path)
        .await
        .map_err(|e| anyhow::anyhow!("读取 PRD 产物文件失败（{}）: {e}", prd.relative_path))?;
    let prd_markdown = String::from_utf8_lossy(&prd_bytes).to_string();

    let artifact_index = artifacts
        .iter()
        // 索引口径 = 其余四产物（ADR-021）：PRD 已全文在场；prototype 是上次生成的
        // 派生产物，不进输入索引
        .filter(|a| !matches!(a.artifact_type, ArtifactType::Prd | ArtifactType::Prototype))
        .map(|a| ArtifactIndexEntry {
            artifact_type_label: a.artifact_type.as_label(),
            file_name: a.file_name.clone(),
            relative_path: a.relative_path.clone(),
        })
        .collect();

    // baselined 未删条目（sealed 基线全部条目均为 baselined 终态）
    let reqs = ReqEntity::find()
        .filter(ReqColumn::BaselineId.eq(baseline_id))
        .filter(ReqColumn::DeletedAt.is_null())
        .all(db)
        .await?;
    let requirement_index = reqs
        .iter()
        .map(|r| RequirementIndexEntry {
            id: r.id,
            title: r.title.clone(),
            story: r.story.clone(),
        })
        .collect();

    Ok(PrototypeInputs {
        prd_markdown,
        artifact_index,
        requirement_index,
    })
}

/// 脚手架组件索引（编译期嵌入，注入系统提示词；源 = scaffold/prototype/registry-index.json，
/// 步骤 01 由脚本从落盘源码自动生成，源码与索引永不错位）。
/// 常驻提示词换来"每页装配只读点过的 2~4 个源文件"的 token 经济（ADR-024 决策 2）
const REGISTRY_INDEX: &str = include_str!("../../scaffold/prototype/registry-index.json");

/// blueprint 输出契约模板（内容直入系统提示词——种子落盘已废除，模板契约只此一条到达路径）
const BLUEPRINT_TEMPLATE: &str = include_str!("templates/prototype/blueprint-template.md");

/// 系统提示词：组装方法论 + 输出契约 + blueprint 契约模板 + registry 索引 + PRD 全文 + 两段索引。
/// 纯函数不做 IO——采集与拼装分离，单测零依赖。
pub fn build_prototype_system_prompt(inputs: &PrototypeInputs) -> String {
    let mut idx_artifacts = String::new();
    for a in &inputs.artifact_index {
        idx_artifacts.push_str(&format!(
            "- {}：{}（read 路径 {}）\n",
            a.artifact_type_label, a.file_name, a.relative_path
        ));
    }
    let mut idx_reqs = String::new();
    for r in &inputs.requirement_index {
        idx_reqs.push_str(&format!("- （id={}）{}：{}\n", r.id, r.title, r.story));
    }
    if idx_artifacts.is_empty() {
        idx_artifacts.push_str("- （无）\n");
    }
    if idx_reqs.is_empty() {
        idx_reqs.push_str("- （无）\n");
    }

    format!(
        "你是产品原型工程师，基于已定稿基线生成一套 vite+React+TS+Tailwind v4 工程的产品原型\
（构建后的 dist 承载需求叙事，可点击 demo）；视觉基座 = devl+coss 全预装脚手架，钉死不可更换。\
脚手架已由系统整体落位到 {work_dir}/（即工程根，含 package.json、vite.config.ts、src/ 全套），\
你只读不装。\n\
\n\
【开工流程（严格按序）】\n\
1. 先读脚手架索引与示例页：read {work_dir}/registry-index.json 全量组件目录，再读 \
{work_dir}/src/pages/index/ 与 {work_dir}/src/pages/list/ 两个示例页源码（各三件），\
掌握\"从 screen/block 组装页面\"的范式——这是零成本熟悉期，此后每页装配只需 read 点过的 \
2~4 个组件源文件。\n\
2. 先蓝图后页面：开工先落盘 {work_dir}/blueprint.md（按下方 blueprint 契约模板填写），\
再逐页组装。\n\
3. 覆盖矩阵必须全覆盖下方需求条目索引的每一条（含 id 引用）；确实无法承载的条目\
在 blueprint「未承载条目声明」段显式列出并给原因，禁止静默遗漏。\n\
4. 每完成一批页面即调 prototype_build 验证，构建报错按报错修复后重跑；\
全部页面完成且构建通过后输出一句话总结收口。\n\
\n\
【组装纪律（硬约束）】\n\
- 新页面从最相近的 screen/block 派生：先 read 其源码再落笔，只改文案/数据/条目数，\
不改结构与样式基调\n\
- 禁止凭记忆脑补组件 props 与类名；需要新组件先 read registry 源码确认可复用性，\
禁止凭印象落笔\n\
- 图表用 screens 已有的图表件承载，统计类页面尽量图表化、少用表格，\
入口页做成 dashboard 驾驶舱形态\n\
- 页面间跳转用相对 <a href>（dist/<page>/index.html 语义）\n\
- 内容用真实感示例数据，禁止 Lorem Ipsum 占位\n\
\n\
【输出契约】\n\
- 每页一个目录 {work_dir}/src/pages/<page>/（index.html + main.tsx + Page.tsx 三件），\
页面名小写 kebab-case；主线入口页 = src/pages/index/（预置示例页在此基础上改）\n\
- 禁止改 src/components、src/screens、src/blocks 下的组件源码（只读白名单）\n\
- 禁止读写 node_modules/ 与 dist/；禁止改 vite.config、package.json、tsconfig\n\
- 交互状态用组件自身 state，允许 useState/useMemo 等基础 hooks\n\
- blueprint 与全部页面落笔到 {work_dir}/；构建由 prototype_build 工具执行，\
dist/ 由系统登记，你不要直接操作 dist/\n\
\n\
【blueprint 契约模板】\n\
{blueprint}\n\
\n\
【registry 组件索引（kind：screen | block | component；path 相对脚手架根，\
workspace_files read 时加 {work_dir}/ 前缀）】\n\
{registry_index}\n\
\n\
【需求条目索引（必须逐条对照覆盖，id 供 blueprint 矩阵引用）】\n\
{idx_reqs}\n\
【其余产物索引（详情按 read 路径按需读取，PRD 已全文附后）】\n\
{idx_artifacts}\n\
【PRD 全文】\n\
{prd}\n\
\n\
完成全部页面与 blueprint 且构建通过后，输出一句话总结（页面数与覆盖情况）即收口，\
不要调用任何登记类操作——原型登记由系统自动完成。",
        work_dir = PROTOTYPE_WORK_DIR,
        blueprint = BLUEPRINT_TEMPLATE,
        registry_index = REGISTRY_INDEX,
        idx_reqs = idx_reqs,
        idx_artifacts = idx_artifacts,
        prd = inputs.prd_markdown,
    )
}
