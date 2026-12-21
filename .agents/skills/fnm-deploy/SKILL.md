---
name: fnm-deploy
description: fde-needs-manager（fnm）上线部署固定流程：停本地站 → 推本地代码 → 远程同步代码并编译 → 远程重启服务并验证。当用户要求上线、部署到 2-Cards、发布最新版本、或调用 /fnm-deploy 时使用。前置条件：cargo test 通过、改动已确认。
---

# fnm 上线部署

固定四步流程，按顺序执行，每步成功才进下一步。拓扑细节见项目记忆「2-Cards 部署拓扑」。

## 前置自检

- `cargo test` 全绿（本地）
- 改动已确认需要上线（不确定时问用户）

## 步骤 1：停本地站

```bash
zsh -ic fnm-down
```

本地栈已停时输出「fnm: 已停止」即幂等通过。**原因**：本地与远端共用同一数据库与队列，同一时间只允许一个 worker 实例运行（双 worker 会竞争消费任务，旧实例还会覆盖新逻辑）。

## 步骤 2：推本地代码

```bash
git add <本次改动文件>   # 按逻辑分批或单次提交，禁止 git add -A
git commit
git push origin main
```

## 步骤 3：远程拉代码 + 编译

远端 `/opt/fnm/src-repo` **不是 git 仓**，同步靠 rsync。**只同步 src/ 与 Cargo.toml/lock，绝不 rsync 整仓**（会覆盖远端 config.toml、target 构建缓存）：

```bash
rsync -az --delete src/ 2-Cards:/opt/fnm/src-repo/src/
rsync -az Cargo.toml Cargo.lock 2-Cards:/opt/fnm/src-repo/
ssh 2-Cards "cd /opt/fnm/src-repo && /root/.cargo/bin/cargo build --release --bin gateway --bin worker 2>&1 | tail -3"
```

- 出现 `kex_exchange_identification: Connection reset` 属瞬时抖动，原样重试一次即可
- **前端有改动时**额外执行：本地 `npm run build` → `rsync -az --delete frontend/dist/ 2-Cards:/opt/fnm/frontend/dist/`（dist 是目录挂载，换文件即生效，nginx 容器不动）
- 数据库迁移在 bin 启动时 `Migrator::up` 自动执行，无需手动跑

## 步骤 4：远程重启 + 验证

```bash
ssh 2-Cards "systemctl restart fnm-gateway fnm-worker && sleep 2 && systemctl is-active fnm-gateway fnm-worker"
```

验证接口（token 从远端配置读取，不落日志）：

```bash
ssh 2-Cards 'TOKEN=$(grep "^api-token" /opt/fnm/etc/config.toml | sed "s/.*= *\"//" | tr -d "\"") && \
  curl -s -o /dev/null -w "gateway 直连: %{http_code}\n" -H "Authorization: Bearer $TOKEN" http://127.0.0.1:18300/api/projects && \
  curl -s -o /dev/null -w "nginx 反代: %{http_code}\n"  -H "Authorization: Bearer $TOKEN" http://127.0.0.1:18380/api/projects'
```

两个均 200 即上线完成。本次改动若涉及移动端点，追加验证 `/api/mobile/projects`（200）。

## 验收口径

- 代码入口：公网 `http://36.137.45.225:23301/fnm/...`（0.31 nginx 剥前缀 → 2-Cards:18380）；内网直连 `http://192.168.0.24:18380`
- 安卓 base_url：`http://36.137.45.225:23301/fnm`，固定 token 已写入 `/opt/fnm/etc/config.toml`
- 前端验收由用户人肉完成，Agent 只负责部署到位并通知

## 红线

- 禁止把本地 config.toml / .env 同步到远端（远端唯一有效配置是 `/opt/fnm/etc/config.toml`，FNM_CONFIG 注入）
- 禁止重启 nginx 容器 `fnm-nginx`（除非改了挂载的 conf，本 skill 流程不涉及）
- 远端只允许一个 worker；任何时刻不得本地、远端同时跑 worker
