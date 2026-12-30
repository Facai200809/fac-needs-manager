//! prototype 管线输入装配（ADR-021/022）：sealed 基线产物/条目 → 系统提示词。
//!
//! 输入装配规则（用户决议）：PRD 全文直接拼入系统提示词，其余四产物与需求条目
//! 只注入索引（类型/展示名/相对路径、条目 id/标题/故事一句话），详情由模型经
//! workspace_files read 按需读取——上下文被索引钉死，不随产物篇幅膨胀。
//!
//! 三步方法论（与模板种子配合，见 templates/prototype/）：
//! ① 先蓝图后页面（blueprint.md 落盘）② 覆盖矩阵全覆盖、缺口显式声明
//! ③ 可点击即止：视觉基线由种子设计系统钉死（design.css 组件类禁自造样式）。
//! 复制 _seeds/design.css 至落笔目录并以 <link> 引入（禁止内联样式段）、
//! 落笔 prototype_work/（登记搬运由 worker 收口）。

use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};

use crate::shared::models::artifact::{self, ArtifactType};
use crate::shared::models::requirement::{Column as ReqColumn, Entity as ReqEntity};
use crate::shared::workspace_fs::WorkspaceFs;

/// 模型落笔目录（workspace 内相对路径；登记收口由 worker 搬运该目录）
pub const PROTOTYPE_WORK_DIR: &str = "prototype_work";

/// 开工用户消息：GLM/Zai 要求 messages 至少含一条 user 消息（system-only 报 1214），
/// 且首轮指令显式化不依赖模型对系统提示词的自觉
pub const KICKOFF_PROMPT: &str =
    "请开始执行：先读取种子文件，落盘 blueprint.md，再逐页产出原型 HTML，完成后输出一句话总结收口。";
/// 种子文件落盘目录（模型落笔目录下）
pub const SEEDS_DIR: &str = "prototype_work/_seeds";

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

/// 系统提示词：三步方法论 + 输出契约 + PRD 全文 + 两段索引 + 模板种子说明。
/// 纯函数不做 IO——采集与拼装分离，单测零依赖。
pub fn build_prototype_system_prompt(inputs: &PrototypeInputs, seeds_dir: &str) -> String {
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
        "你是产品原型工程师，基于已定稿基线生成一套多文件纯 HTML 产品原型\
（可点击 demo，承载需求叙事，视觉基线由种子设计系统钉死）。\n\
\n\
【开工流程（三步方法论，严格按序）】\n\
1. 先读种子再开工：用 workspace_files read 读取 {seeds_dir}/ 目录下的全部文件\
（design.css 设计系统、blueprint 模板与页面骨架），落笔形态对齐骨架约定。\n\
2. 先蓝图后页面：开工先落盘 {work_dir}/blueprint.md（按模板契约：页面清单×需求\
条目覆盖矩阵 / 流程主线 / 未承载条目显式声明 / 迭代记录段），再逐页产出 HTML。\n\
3. 覆盖矩阵必须全覆盖下方需求条目索引的每一条（含 id 引用）；确实无法承载的条目\
在 blueprint「未承载条目声明」段显式列出并给原因，禁止静默遗漏。\n\
4. 可点击即止 + 视觉基线钉死：页面间导航可点击跳转、表单可提交并给出前端反馈、列表/详情/\
表单三类页面按需承载；内容用真实感示例数据，禁止 Lorem Ipsum 占位；\
视觉基线三连：①一律使用 design.css 组件类，禁止自造配色/圆角/阴影；②布局遵守【布局纪律】；③严禁动画与第三方依赖。\n\
\n\
【输出契约】\n\
- 全部落笔到 {work_dir}/ 目录（workspace 内相对路径）\n\
- 入口唯一：{work_dir}/index.html（预览与登记都以此为入口）\n\
- 页面间跳转与资源（css/js/图片）一律相对引用，禁止绝对路径与外链\n\
- 多文件纯 HTML/CSS/JS，禁止任何构建步骤与外部依赖\n\
- 将 _seeds/design.css 复制为 {work_dir}/design.css，全部页面以 <link rel=\"stylesheet\" href=\"design.css\"> 引入，禁止任何页面内联样式段\n\
\n\
【布局纪律】\n\
- 间距遵循 8 的倍数栅格，相邻内容近、分组之间远（留白即分组）\n\
- 层次靠字重与灰度，不靠字号堆叠，每页只有一个 h1\n\
- 状态语义用 badge 承载，颜色克制（除语义色外只用灰阶）\n\
- 列表用 table 或 card 承载，空态用 empty 类，操作按钮归右\n\
- 表单分区放入 card，字段用 field 类，主操作唯一\n\
\n\
【需求条目索引（必须逐条对照覆盖，id 供 blueprint 矩阵引用）】\n\
{idx_reqs}\n\
【其余产物索引（详情按 read 路径按需读取，PRD 已全文附后）】\n\
{idx_artifacts}\n\
【PRD 全文】\n\
{prd}\n\
\n\
完成全部页面与 blueprint 后，输出一句话总结（页面数与覆盖情况）即收口，\
不要调用任何登记类操作——原型登记由系统自动完成。",
        seeds_dir = seeds_dir,
        work_dir = PROTOTYPE_WORK_DIR,
        idx_reqs = idx_reqs,
        idx_artifacts = idx_artifacts,
        prd = inputs.prd_markdown,
    )
}

/// 种子文件静态嵌入（编译期，运行零 fs 依赖；worker 进程自包含）
const SEED_BLUEPRINT: &str = include_str!("templates/prototype/blueprint-template.md");
const SEED_DESIGN_CSS: &str = include_str!("templates/prototype/design.css");
const SEED_BASE_HTML: &str = include_str!("templates/prototype/base.html");
const SEED_PAGE_LIST: &str = include_str!("templates/prototype/page-list.html");
const SEED_PAGE_DETAIL: &str = include_str!("templates/prototype/page-detail.html");
const SEED_PAGE_FORM: &str = include_str!("templates/prototype/page-form.html");

/// 种子清单（落盘相对路径 → 内容）：模型开工前 read 即得，确定性内容不花 LLM 轮次
const SEEDS: &[(&str, &str)] = &[
    ("blueprint-template.md", SEED_BLUEPRINT),
    ("design.css", SEED_DESIGN_CSS),
    ("base.html", SEED_BASE_HTML),
    ("page-list.html", SEED_PAGE_LIST),
    ("page-detail.html", SEED_PAGE_DETAIL),
    ("page-form.html", SEED_PAGE_FORM),
];

/// run 启动前落盘种子到模型落笔目录下 _seeds/（幂等覆盖）；返回种子目录相对路径。
/// 种子内容与提示词三步方法论、blueprint 输出契约配合（模板模板契约写入种子文件）
pub async fn write_seeds(ws: &WorkspaceFs) -> anyhow::Result<String> {
    for (name, content) in SEEDS {
        let path = format!("{SEEDS_DIR}/{name}");
        ws.write(&path, content.as_bytes()).await?;
    }
    Ok(SEEDS_DIR.to_string())
}
