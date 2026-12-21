# 步骤 09：安卓接入文档更新与全量验收

> 文件：`docs/android-api-guide.md`（改）、`scripts/mobile-api-test.sh`（改）
> 依赖：[步骤 08](./08-spec-contracts.md)（契约定稿）

---

## 目标

安卓对接文档新增访谈模式章节（上报/录音/题卡 SSE/历史 GET/wrap_up 渲染），扩展接口测试脚本覆盖访谈端点，全量验收。

---

## 文档新增章节（android-api-guide.md）

```
## 访谈模式接入（ADR-018）

### 1. 前置
- 建项目：POST /api/projects 带 mode="interview"（响应即含预置 open 基线）
- 鉴权与 base_url 不变（Bearer token）

### 2. 访谈上报
- POST /interview/report：segments 数组契约（speaker/startSec/endSec/text）
- 节奏：当前 2 分钟一次，端侧可调；服务端无节奏假设
- 时间轴铁律：ASR 时间戳必须与录音文件同一起点（从按下录音起算）——溯源跳录音依赖此对齐

### 3. 录音 chunk
- POST /interview/recording?seq=&startSec=&endSec=：60s 定长切分、录完即传
- 幂等：同 seq 重传覆盖；失败重传不建会话

### 4. 题卡接收
- GET /stream/questions：SSE 事件结构、重连行为（回放当前卡）
- GET /interview/questions?after=&limit=：历史卡、断连窗口补齐用法
- 提词卡渲染：main 主显、follow_ups 折叠备选；status=listen 显示"继续倾听"态卡；
  status=wrap_up 渲染为结束卡（视觉区分 + "结束录音"引导按钮）——
  收到 wrap_up 后客户经理仍可继续上报（信号可被无视，新题卡自动覆盖）

### 5. 结束访谈
- 停止上报 + 停止传 chunk 即结束；无收口接口——条目确认/基线/产物由一级交付在 web 端完成
```

## 测试脚本扩展（mobile-api-test.sh）

```
+ 建 interview 项目 → 确认预置基线
+ report 上报 3 片段（含 speaker 标签）→ 断言 202 + seq 递增 + Start run 完成
+ recording 上传 2 chunks → 重传同 seq → 断言覆盖不报错
+ 题卡流：出题后 GET stream 首事件 = 当前卡；GET questions 倒序含全部卡
+ wrap_up 流转模拟（构造判据满足的对话）→ 断言 wrap_up 卡后继续上报可恢复 ask 卡
+ questionnaire 模式回归：meeting/transcript 既有流程不受影响
```

## 全量验收

```bash
cargo check && cargo test          # 全绿（含新增：校准纯函数三场景/折叠/题卡解析/端点集成）
python .agents/skills/facai-selfcheck/scripts/selfcheck.py
bash scripts/mobile-api-test.sh    # 实测 13+N 项全通过
```

人工验收项（按用户约定，前端/安卓侧由用户人肉完成）：
- Agent 启动 gateway/worker 后通知用户；PAD 侧提词卡/结束卡视觉效果由用户决定
