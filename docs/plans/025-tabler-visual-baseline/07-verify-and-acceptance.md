# 步骤 07：验证与验收

> 文件：无新文件（执行验证）
> 依赖：[步骤 06](./06-contract-and-docs-sync.md)

---

## 目标

全链路验证通过后交用户人肉验收视觉效果；验收通过后按 fnm-deploy 流程上线。

---

## 验证清单（按序执行，全绿才进人肉验收）

```bash
# ① 编译（含 include_bytes! 嵌入正确性——路径错即编译失败）
cargo check

# ② 全量测试（测试库铁律：FDE_TEST_DATABASE_URL 指向独立 fnm_test，禁指开发库）
FDE_TEST_DATABASE_URL="postgresql://$(whoami)@127.0.0.1:5432/fnm_test" cargo test

# ③ 代码自检（模块依赖方向 / 错误处理 / 测试归口 / 契约同步）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
```

本地端到端验收（服务启停用 fnm-up/fnm-down，**禁沙箱启动**）：

1. 本地起 gateway/worker
2. 对既有项目触发一次「生成产品原型」（sealed 基线）
3. 检查 `workspace/{pid}/prototype_work/`：assets/ 四件在场、_seeds/ 六骨架在场、生成的 HTML 引用 `assets/` 相对路径
4. 检查产物登记：`artifacts/prototype/baseline{n}/` 含 assets/ 与全部页面、不含 _seeds/
5. 前端原型预览逐页打开：视觉为 Tabler 成品感、页间导航可点击、表单可提交

---

## 验收口径与后续动作

- **前端/视觉验收由用户人肉完成**：Agent 只保证机制正确（资产在场、引用合法、搬运完整），好不好看由用户判定
- 用户验收不通过的处理路径：视觉细节问题 → 调骨架或 override（品牌色）；结构派生错误多 → 回到步骤 03 收紧白名单纪律或补高频类名速查表（预案）
- 验收通过 → `cargo test` 全绿已满足 fnm-deploy 前置，走 `/fnm-deploy` 上线
- 上线后线上触发一次原型生成做冒烟（本地与远端共用库，同一时间只允许一个 worker）

---

## 设计要点

1. **冒烟必须覆盖"模型真实行为"**：单测的 mock provider 无法暴露"模型脑补类名/乱改 assets"类问题，本地一次真实生成是白名单纪律有效性的唯一实证
2. **不再保留 /tmp/tabler-eval 依赖**：vendor 后种子全部进仓（编译期嵌入），调研目录可弃
