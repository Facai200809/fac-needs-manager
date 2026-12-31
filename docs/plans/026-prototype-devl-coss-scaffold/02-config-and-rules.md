# 步骤 02：[prototype] 配置段与领域规则同步

> 文件：`src/shared/config.rs`、`.agents/rules/domain-extra-rule.md`
> 依赖：无

---

## 目标

新增原型构建链路所需的配置项（复用既有 config.toml 分段惯例，不新增零散环境变量），并在领域规则中为两处不可避免的"越界"动作登记豁免口径。

---

## 核心定义

config.rs 追加（kebab-case TOML 惯例与现有一致）：

```rust
/// [prototype] 段（ADR-024）：构建链路配置，缺段全默认
#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "kebab-case", default)]
pub struct PrototypeSection {
    /// 脚手架模板根（worker 落位源；相对 cwd）
    pub scaffold_root: String,          // 默认 "scaffold/prototype"
    /// npm 可执行文件路径（2-Cards 可能非标准 PATH）
    pub npm_path: String,               // 默认 "npm"
    /// 单次构建超时（秒），超时杀进程判失败
    pub build_timeout_secs: u64,        // 默认 600
}

// AppConfig 追加字段
pub struct AppConfig {
    ...
    /// 原型构建链路配置（[prototype]，默认见 PrototypeSection）
    pub prototype: PrototypeSection,
}
```

from_toml_str 的 File struct 追加 `prototype: PrototypeSection`；`impl Default` 语义由 `#[serde(default)]` + 字段级默认承接。

domain-extra-rule.md §2 追加豁免注记（补充指引段）：

```markdown
- **原型构建链路豁免（ADR-024）**：① worker/scaffold.rs 读 scaffold_root 属系统资产
  装配（脚手架体积数 MB，不宜 include_bytes 嵌入），是 §2 的登记豁免点，与队列适配器
  的 SQL 豁免同性质；② npm/vite 构建子进程在项目 workspace 内写文件（node_modules/dist），
  属固定命令副作用、cwd 钉死项目目录，不经 WorkspaceFs；agent 侧仅允许经
  agent/prototype_support.rs 的受控执行体发起，禁止模型传参
```

---

## 调用关系

```
config.toml [prototype] ──▶ AppConfig.prototype ──▶ runner（步骤 06 消费）
                                    │
                                    └─▶ PrototypeBuildCfg 注入（步骤 04 消费）
```

---

## 设计要点

1. **不新增环境变量**：走 config.toml 分段（用户既定偏好——配置碎片化红线）；FNM_CONFIG 单一来源
2. **豁免必须登记**：两处越界（worker 读脚手架、子进程写文件）都是静态检测/人工审核的靶子，先在规则文件登记口径，selfcheck/ review 才有依据
3. **npm-path 可配**：2-Cards 的 node 可能走 nvm 非标准 PATH，不假设环境
