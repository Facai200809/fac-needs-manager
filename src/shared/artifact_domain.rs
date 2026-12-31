//! 产物登记唯一入口（ADR-012）：搬运 artifacts/{type_dir}/{日期}-baseline{n}.{ext}
//! + 覆盖语义 + sealed 冻结。
//!
//! 登记发生在变更周期内：目标 = 当前活跃 open 基线（NoOpenBaseline 守卫）；
//! 同 (基线, 类型) 二次登记 = 替换文件 + 更新登记行（唯一索引兜底）；
//! sealed 后 registry 一律拒绝，产物的"不可篡改历史"与基线快照同级。
//!
//! fs 搬运不参与 DB 事务，顺序定为"先搬运后入库"——搬运成功入库失败会留下
//! 孤儿文件（可接受，下次覆盖自愈）；入库成功而搬运失败不可能发生（先搬后写）。

use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
};

use crate::shared::baseline_domain::{self, BaselineError};
use crate::shared::events::{EV_ARTIFACT_UPDATED, RunEvent, notify_event};
use crate::shared::models::artifact::{self, ActiveModel as ArtifactActive, ArtifactType};
use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::baseline::{self, BaselineStatus};
use crate::shared::schema::api::ArtifactOut;
use crate::shared::workspace_fs::WorkspaceFs;

/// 产物领域错误
#[derive(Debug, thiserror::Error)]
pub enum ArtifactError {
    #[error("当前无进行中的基线（open），产物无处归属")]
    NoOpenBaseline,
    #[error("基线已定稿，产物冻结，不可登记或覆盖")]
    BaselineSealed,
    #[error("原型登记目标必须是 sealed 基线（当前基线不存在或未定稿）")]
    PrototypeBaselineNotSealed,
    #[error("源文件不存在：{0}")]
    SourceMissing(String),
    #[error("路径越界或非法：{0}")]
    InvalidPath(String),
    #[error(transparent)]
    Baseline(#[from] BaselineError),
    #[error(transparent)]
    Db(#[from] sea_orm::DbErr),
    #[error(transparent)]
    Fs(#[from] anyhow::Error),
}

/// 登记入参：模型自由落笔路径（workspace 内相对路径，不要求 artifacts/ 前缀）
/// + 产物类型两参数（ADR-012：归属与版本语义由服务端推导，模型不传基线）。
#[derive(Debug, Clone)]
pub struct RegisterInput {
    pub source_rel_path: String,
    pub artifact_type: ArtifactType,
}

/// 源文件扩展名提取（仅取最后一段，白名单化：小写字母数字，长度 ≤ 12）。
/// 非法/缺失返回 None——扩展名拼进目标路径前必须清洗，防 `../` 借扩展名注入。
fn sanitized_ext(source_rel_path: &str) -> Option<String> {
    let name = source_rel_path
        .rsplit('/')
        .next()
        .unwrap_or(source_rel_path);
    let ext = name.rsplit_once('.').map(|(_, e)| e)?;
    let ext = ext.to_ascii_lowercase();
    if ext.is_empty() || ext.len() > 12 || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(ext)
}

/// 从 markdown 内容摘取展示标题：首个 ATX 标题行（# ~ ######），剥井号后清洗
/// （去路径分隔符与控制字符、压缩空白、60 字符截断）。首个非空行不是标题 → None
/// （不拿正文首句当标题）。file_name 仅作展示名/Content-Disposition，不参与落盘路径，
/// 故允许任意中文标题（如"验收标准文档（Gherkin，V2.2 细化版）"）
fn markdown_title(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let rest = line.strip_prefix('#')?;
        let title = rest.trim_start_matches('#').trim_end_matches('#').trim();
        if title.is_empty() {
            return None;
        }
        let cleaned = title
            .chars()
            .filter(|c| !c.is_control() && *c != '/' && *c != '\\')
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        return Some(cleaned.chars().take(60).collect());
    }
    None
}

/// 按扩展名推断预览 Content-Type（md 是首类预览目标；其余浏览器下载兜底）。
/// 原型静态资源映射（ADR-021）：html/css/js/图片/字体等供目录级预览端点内联渲染
pub fn content_type_of(relative_path: &str) -> &'static str {
    match sanitized_ext(relative_path).as_deref() {
        Some("md") => "text/markdown",
        Some("txt") => "text/plain",
        Some("csv") => "text/csv",
        Some("html") | Some("htm") => "text/html",
        Some("css") => "text/css",
        Some("js") | Some("mjs") => "application/javascript",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// 唯一登记入口（先搬运后入库，覆盖语义）：
///   1. 守卫：active_baseline → None 则 NoOpenBaseline；目标恒为 open 基线，
///      sealed 冻结在结构上成立（登记行只落在 open 基线，seal 后无新登记通道）
///   2. 校验源文件存在（WorkspaceFs 前置探测）；路径经 WorkspaceFs 前缀校验（红线 §2）
///   3. 目标名 = artifacts/{type_dir}/{YYYY年M月D日}-baseline{version_no}.{源扩展名}；
///      展示名 file_name = md 文档首个标题（AI 生成真名，摘取失败回退类型标签）
///   4. 搬运：读源 bytes → 写目标路径 → 删源文件
///   5. 入库/覆盖：按 (baseline_id, artifact_type) 查登记行
///      有 → 更新 relative_path/updated_at（覆盖）   无 → 插入新行
pub async fn register_artifact(
    db: &DatabaseConnection,
    ws: &WorkspaceFs,
    project_id: i64,
    input: RegisterInput,
) -> Result<(artifact::Model, i32), ArtifactError> {
    // 1. 守卫：目标 = 当前活跃基线。无 open 时区分两种引导：
    //    从未开周期 → NoOpenBaseline（产物无处归属）；
    //    刚定稿（存在 sealed 历史）→ BaselineSealed（产物冻结，需开新周期才能登记）
    let active = baseline_domain::active_baseline(db, project_id).await?;
    let baseline = match active {
        Some(b) => b,
        None => {
            let has_sealed = baseline::Entity::find()
                .filter(baseline::Column::ProjectId.eq(project_id))
                .filter(baseline::Column::Status.eq(BaselineStatus::Sealed))
                .one(db)
                .await?
                .is_some();
            return Err(if has_sealed {
                ArtifactError::BaselineSealed
            } else {
                ArtifactError::NoOpenBaseline
            });
        }
    };

    // 2. 路径校验 + 源文件存在性（resolve 单点做目录穿越拦截）
    ws.resolve(&input.source_rel_path)
        .map_err(|e| ArtifactError::InvalidPath(e.to_string()))?;
    let exists = ws
        .exists(&input.source_rel_path)
        .await
        .map_err(|e| ArtifactError::InvalidPath(e.to_string()))?;
    if !exists {
        return Err(ArtifactError::SourceMissing(input.source_rel_path.clone()));
    }

    // 3. 读源文件（搬运 + md 标题摘取共用）：目标路径扩展名白名单化后拼接
    let t = &input.artifact_type;
    let date = chrono::Local::now().format("%Y年%-m月%-d日").to_string();
    let ext = sanitized_ext(&input.source_rel_path);
    let bytes = ws.read(&input.source_rel_path).await?;
    // 展示名：md 取文档首个标题（AI 生成的真实标题，避免同类型产物同名），
    // 摘不到回退类型标签；非 md 无法文本摘取，维持类型标签
    let file_name = match ext.as_deref() {
        Some("md") => markdown_title(&bytes).unwrap_or_else(|| format!("{}.md", t.as_label())),
        Some(e) => format!("{}.{}", t.as_label(), e),
        None => t.as_label().to_string(),
    };
    let target_rel = match &ext {
        Some(e) => format!(
            "artifacts/{}/{}-baseline{}.{}",
            t.as_dir_name(),
            date,
            baseline.version_no,
            e
        ),
        None => format!(
            "artifacts/{}/{}-baseline{}",
            t.as_dir_name(),
            date,
            baseline.version_no
        ),
    };

    // 4. 搬运：写目标 → 删源（同一 WorkspaceFs，路径已校验）
    ws.write(&target_rel, &bytes).await?;
    ws.delete(&input.source_rel_path).await?;

    // 5. 入库/覆盖：唯一索引 (baseline_id, artifact_type) 兜底，"重复登记"天然是 UPDATE
    let now = now_millis();
    let existing = artifact::Entity::find()
        .filter(artifact::Column::BaselineId.eq(baseline.id))
        .filter(artifact::Column::ArtifactType.eq(t.clone()))
        .one(db)
        .await?;
    let (action, model) = match existing {
        Some(row) => {
            let updated = ArtifactActive {
                id: Set(row.id),
                relative_path: Set(target_rel),
                file_name: Set(file_name),
                updated_at: Set(now),
                ..Default::default()
            }
            .update(db)
            .await?;
            ("overwritten", updated)
        }
        None => {
            let inserted = ArtifactActive {
                id: Set(next_id()),
                project_id: Set(project_id),
                baseline_id: Set(baseline.id),
                artifact_type: Set(t.clone()),
                relative_path: Set(target_rel),
                file_name: Set(file_name),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(db)
            .await?;
            ("registered", inserted)
        }
    };

    tracing::info!(
        project_id,
        artifact_id = model.id,
        baseline_id = baseline.id,
        version_no = baseline.version_no,
        action,
        "产物已归档至基线"
    );
    // 事件通知 best-effort（与 baseline seal 同哲学）：登记已生效，通知失败不回滚
    if let Err(e) = notify_event(
        db,
        &RunEvent {
            project_id,
            kind: EV_ARTIFACT_UPDATED.to_string(),
            payload: json_payload(&model, &baseline.version_no, action),
        },
    )
    .await
    {
        tracing::warn!(project_id, artifact_id = model.id, error = %e, "EV_ARTIFACT_UPDATED 通知失败（登记已生效）");
    }
    Ok((model, baseline.version_no))
}

/// SSE payload（camelCase；fileName/updatedAt 随信封下发，前端提示卡与就地更新免二次拉取）
fn json_payload(m: &artifact::Model, version_no: &i32, action: &str) -> serde_json::Value {
    serde_json::json!({
        "artifactId": m.id,
        "artifactType": m.artifact_type.as_str(),
        "typeLabel": m.artifact_type.as_label(),
        "baselineId": m.baseline_id,
        "versionNo": version_no,
        "fileName": m.file_name,
        "relativePath": m.relative_path,
        "updatedAt": m.updated_at,
        "action": action,
    })
}

/// 列表（按项目，联查基线 version_no，updated_at 降序；前端按类型分组渲染）
pub async fn list_artifacts(
    db: &DatabaseConnection,
    project_id: i64,
) -> Result<Vec<ArtifactOut>, ArtifactError> {
    let rows = artifact::Entity::find()
        .filter(artifact::Column::ProjectId.eq(project_id))
        .order_by_desc(artifact::Column::UpdatedAt)
        .all(db)
        .await?;
    // 基线 id → version_no 联查（产物版本永远说基线的版本）
    let baselines = baseline::Entity::find()
        .filter(baseline::Column::ProjectId.eq(project_id))
        .filter(baseline::Column::Status.is_in([BaselineStatus::Open, BaselineStatus::Sealed]))
        .all(db)
        .await?;
    let version_of: std::collections::HashMap<i64, i32> =
        baselines.iter().map(|b| (b.id, b.version_no)).collect();
    Ok(rows
        .into_iter()
        .map(|m| {
            let version_no = version_of.get(&m.baseline_id).copied().unwrap_or(0);
            ArtifactOut {
                id: m.id,
                baseline_id: m.baseline_id,
                baseline_version_no: version_no,
                artifact_type: m.artifact_type.as_str().to_string(),
                type_label: m.artifact_type.as_label().to_string(),
                file_name: m.file_name,
                relative_path: m.relative_path,
                created_at: m.created_at,
                updated_at: m.updated_at,
            }
        })
        .collect())
}

/// 预览读源（gateway 文件接口内核）：WorkspaceFs 读 bytes + content-type 推断。
/// 路径只来自登记行（gateway 不收 relative_path 参数，预览无路径穿越面）。
pub async fn read_artifact_file(
    ws: &WorkspaceFs,
    relative_path: &str,
) -> Result<(Vec<u8>, &'static str), ArtifactError> {
    let bytes = ws.read(relative_path).await?;
    let ct = content_type_of(relative_path);
    Ok((bytes, ct))
}

/// 原型登记入参：模型落笔目录（workspace 内相对路径）+ 显式指定 sealed 基线
/// （项目 id 由守卫查得的基线行推导，调用方无需冗余传参）。
#[derive(Debug, Clone)]
pub struct PrototypeRegisterInput {
    /// 约定 prototype_work/dist（构建产物，ADR-024），由 worker 收口传入
    pub source_dir_rel_path: String,
    /// sealed 基线（非活跃 open 基线推导）
    pub baseline_id: i64,
}

/// 按基线查原型登记行（gateway 触发/预览、前端切换用）
pub async fn find_prototype(
    db: &DatabaseConnection,
    project_id: i64,
    baseline_id: i64,
) -> Result<Option<artifact::Model>, sea_orm::DbErr> {
    artifact::Entity::find()
        .filter(artifact::Column::ProjectId.eq(project_id))
        .filter(artifact::Column::BaselineId.eq(baseline_id))
        .filter(artifact::Column::ArtifactType.eq(ArtifactType::Prototype))
        .one(db)
        .await
}

/// 原型与基线一对一定位：sealed 基线是否存在于该项目（register_prototype 守卫前置）
async fn sealed_baseline(
    db: &DatabaseConnection,
    baseline_id: i64,
) -> Result<Option<baseline::Model>, sea_orm::DbErr> {
    baseline::Entity::find_by_id(baseline_id)
        .filter(baseline::Column::Status.eq(BaselineStatus::Sealed))
        .one(db)
        .await
}

/// 目录搬运：把源目录下全部文件（递归）按相对子路径搬到目标目录下。
/// 返回搬运文件数；路径校验由 WorkspaceFs resolve 单点拦截穿越。
async fn move_dir(ws: &WorkspaceFs, src_prefix: &str, dst_prefix: &str) -> anyhow::Result<usize> {
    let src_dir_prefix = format!("{}/", src_prefix.trim_end_matches('/'));
    let entries = ws.list().await?.into_iter().filter(|e| {
        !e.is_dir
            && (e.path == src_prefix.trim_end_matches('/') || e.path.starts_with(&src_dir_prefix))
    });
    let mut moved = 0usize;
    for e in entries {
        let sub = e.path.strip_prefix(&src_dir_prefix).unwrap_or_default();
        let target = format!("{}/{}", dst_prefix.trim_end_matches('/'), sub);
        let bytes = ws.read(&e.path).await?;
        ws.write(&target, &bytes).await?;
        ws.delete(&e.path).await?;
        moved += 1;
    }
    Ok(moved)
}

/// 清空目标目录下全部文件（覆盖登记防旧文件残留暴露给预览；空目录无害保留）
async fn clear_dir(ws: &WorkspaceFs, dir_prefix: &str) -> anyhow::Result<()> {
    let dir = dir_prefix.trim_end_matches('/');
    let dir_prefix = format!("{dir}/");
    let entries = ws
        .list()
        .await?
        .into_iter()
        .filter(|e| !e.is_dir && e.path.starts_with(&dir_prefix));
    for e in entries {
        ws.delete(&e.path).await?;
    }
    Ok(())
}

/// 原型入口文件名：登记行 relative_path 与目录级预览的默认页恒指向它
const PROTOTYPE_ENTRY: &str = "index.html";

/// 登记原型：目录搬运变体（ADR-021，sealed 冻结例外唯一口）。
///   1. 守卫：基线存在且 status=sealed（否则 PrototypeBaselineNotSealed——原型
///      登记目标必然是 sealed 基线，与五类"活跃 open 基线"语义结构性不同）
///   2. 守卫：源目录存在且非空（SourceMissing）；路径经 WorkspaceFs 前缀校验（红线 §2）
///   3. 守卫：源目录根必须有入口 index.html（登记行与 iframe 预览都以它为默认页，
///      缺入口 = 死链，必须 fail-fast 而非静默登记）
///   4. 目标 = artifacts/prototype/baseline{version_no}/；覆盖先清空目标目录
///      （预览端点暴露目录内全部文件，残留旧文件 = 预览到已被覆盖的脏页面）
///   5. 搬运：源目录逐文件读写到目标（复用 WorkspaceFs list + read + write）
///   6. 入库/覆盖：UNIQUE (baseline_id, prototype) 命中 → UPDATE relative_path/
///      updated_at；否则 INSERT；relative_path = 入口 index.html 完整相对路径
///
/// fs 先搬后入库（孤儿下次覆盖自愈，与既有 register 同序）；成功 NOTIFY EV_ARTIFACT_UPDATED
pub async fn register_prototype(
    db: &DatabaseConnection,
    ws: &WorkspaceFs,
    input: PrototypeRegisterInput,
) -> Result<artifact::Model, ArtifactError> {
    // 1. sealed 基线守卫（唯一口：例外只存在于本函数，不碰 register_artifact 守卫链）
    let baseline = sealed_baseline(db, input.baseline_id)
        .await?
        .ok_or(ArtifactError::PrototypeBaselineNotSealed)?;
    let project_id = baseline.project_id;
    let source_dir = input.source_dir_rel_path.trim_end_matches('/');

    // 2. 源目录守卫：路径校验 + 存在且非空
    ws.resolve(&input.source_dir_rel_path)
        .map_err(|e| ArtifactError::InvalidPath(e.to_string()))?;
    let source_files = ws
        .list()
        .await?
        .into_iter()
        .filter(|e| {
            !e.is_dir
                && (e.path == input.source_dir_rel_path
                    || e.path.starts_with(&format!(
                        "{}/",
                        input.source_dir_rel_path.trim_end_matches('/')
                    )))
        })
        .count();
    if source_files == 0 {
        return Err(ArtifactError::SourceMissing(
            input.source_dir_rel_path.clone(),
        ));
    }

    // 3. 入口守卫：登记行 relative_path 与 iframe 目录级预览的默认页都恒为
    //    index.html（步骤 6），源目录缺入口 = 登记出死链，必须 fail-fast
    let entry_req = format!("{source_dir}/{PROTOTYPE_ENTRY}");
    if !ws.exists(&entry_req).await? {
        return Err(ArtifactError::SourceMissing(entry_req));
    }

    // 4. 目标目录：覆盖先清子目录（安全要求而非洁癖：预览端点暴露目录内全部文件，
    //    残留旧文件 = 预览到已被覆盖的脏页面）
    let target_dir = format!(
        "artifacts/{}/baseline{}",
        ArtifactType::Prototype.as_dir_name(),
        baseline.version_no
    );
    clear_dir(ws, &target_dir).await?;

    // 5. 搬运（先搬后入库）
    let moved = move_dir(ws, source_dir, &target_dir).await?;
    tracing::info!(
        project_id,
        baseline_id = baseline.id,
        version_no = baseline.version_no,
        files = moved,
        "原型目录已搬运"
    );

    // 6. 入库/覆盖：唯一索引 (baseline_id, artifact_type) 兜底
    let now = now_millis();
    let relative_path = format!("{target_dir}/{PROTOTYPE_ENTRY}");
    let existing = find_prototype(db, project_id, baseline.id).await?;
    let (action, model) = match existing {
        Some(row) => {
            let updated = ArtifactActive {
                id: Set(row.id),
                relative_path: Set(relative_path),
                updated_at: Set(now),
                ..Default::default()
            }
            .update(db)
            .await?;
            ("overwritten", updated)
        }
        None => {
            let inserted = ArtifactActive {
                id: Set(next_id()),
                project_id: Set(project_id),
                baseline_id: Set(baseline.id),
                artifact_type: Set(ArtifactType::Prototype),
                relative_path: Set(relative_path),
                file_name: Set(ArtifactType::Prototype.as_label().to_string()),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(db)
            .await?;
            ("registered", inserted)
        }
    };

    tracing::info!(
        project_id,
        artifact_id = model.id,
        baseline_id = baseline.id,
        version_no = baseline.version_no,
        action,
        "产品原型已登记至基线"
    );
    // 事件通知 best-effort（与既有 register 同哲学）：登记已生效，通知失败不回滚
    if let Err(e) = notify_event(
        db,
        &RunEvent {
            project_id,
            kind: EV_ARTIFACT_UPDATED.to_string(),
            payload: json_payload(&model, &baseline.version_no, action),
        },
    )
    .await
    {
        tracing::warn!(project_id, artifact_id = model.id, error = %e, "EV_ARTIFACT_UPDATED 通知失败（登记已生效）");
    }
    Ok(model)
}
