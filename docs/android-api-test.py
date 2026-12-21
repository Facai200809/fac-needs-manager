#!/usr/bin/env python3
"""FDE 移动端 API 可用性自测脚本（仅 Python 标准库，无第三方依赖）。

用法：
    python3 docs/android-api-test.py --base http://127.0.0.1:8080 --token <token>
    python3 docs/android-api-test.py --base http://127.0.0.1:8080 --token <token> --mode interview

默认覆盖：网关存活 → 移动端鉴权（无/错 token → 401）→ 未配置 token → 503
→ 项目列表（移动端 GET /api/mobile/projects → 200）→ 片段上行（空/超长 → 400，正常 → 202 + seq 递增）
→ 问卷 SSE 通道建立 → 答卷提交（不存在轮次 → 404）。

--mode interview 追加访谈模式用例（ADR-018）：interview 项目创建 → report 校验链
（空 segments/时间轴倒挂/超时长 400，questionnaire 项目打访谈端点 400）→ 正常上报 202
→ 录音 chunk 落盘 202 + 同 seq 幂等覆盖 → 题卡历史 GET 倒序分页。
"""
import argparse
import json
import sys
import time
import urllib.error
import urllib.request

PASS, FAIL = 0, 0


def check(name, cond, detail=""):
    global PASS, FAIL
    tag = "PASS" if cond else "FAIL"
    if cond:
        PASS += 1
    else:
        FAIL += 1
    print(f"[{tag}] {name}" + (f" —— {detail}" if detail and not cond else ""))


def req(method, url, token=None, body=None, raw=None, content_type="application/json", timeout=10):
    """发请求，返回 (status, 响应体字符串)"""
    headers = {}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    data = None
    if raw is not None:
        data = raw
        headers["Content-Type"] = content_type
    elif body is not None:
        data = json.dumps(body).encode()
        headers["Content-Type"] = content_type
    r = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(r, timeout=timeout) as resp:
            return resp.status, resp.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")
    except urllib.error.URLError as e:
        return -1, f"连接失败: {e.reason}"


def multipart_create_project(base, mode=None):
    """创建测试项目（multipart，字段 name + mode）；返回 project_id 或 None"""
    boundary = "----fnmtestboundary"
    parts = [f"--{boundary}\r\n",
             'Content-Disposition: form-data; name="name"\r\n\r\n',
             f"安卓接入自测-{int(time.time())}\r\n"]
    if mode:
        parts += [f"--{boundary}\r\n",
                  'Content-Disposition: form-data; name="mode"\r\n\r\n',
                  f"{mode}\r\n"]
    parts.append(f"--{boundary}--\r\n")
    raw = "".join(parts).encode()
    status, text = req("POST", f"{base}/api/projects",
                       raw=raw, content_type=f"multipart/form-data; boundary={boundary}")
    if status != 201:
        print(f"  创建测试项目失败：{status} {text[:200]}")
        return None
    return json.loads(text).get("id")


def main():
    ap = argparse.ArgumentParser(description="FDE 移动端 API 可用性自测")
    ap.add_argument("--base", default="http://127.0.0.1:8080", help="网关地址")
    ap.add_argument("--token", default=None, help="移动端点 Bearer token（必填才能测鉴权链路）")
    ap.add_argument("--mode", default=None, choices=["interview"],
                    help="追加访谈模式用例（ADR-018）")
    args = ap.parse_args()
    base, token = args.base.rstrip("/"), args.token

    print(f"目标：{base}")

    # 0. 网关存活（公共 API 不受 token 约束）
    status, _ = req("GET", f"{base}/api/projects")
    check("网关存活（GET /api/projects = 200）", status == 200, f"实际 {status}")

    if not token:
        print("\n未提供 --token：跳过移动端链路（可先测 503 禁用行为）")
        status, text = req("GET", f"{base}/api/projects/1/stream/questionnaires")
        check("未配置/未提供 token 时移动端被拒", status in (401, 503), f"实际 {status} {text[:80]}")
        print(f"\n结果：{PASS} 通过 / {FAIL} 失败")
        sys.exit(1 if FAIL else 0)

    # 1. 创建测试项目
    project_id = multipart_create_project(base)
    check("创建测试项目（201，拿到 id）", project_id is not None)
    if not project_id:
        print(f"\n结果：{PASS} 通过 / {FAIL} 失败")
        sys.exit(1)

    def murl(path):
        return f"{base}/api/mobile/projects/{project_id}/{path}"

    # 2. 移动端项目列表（token 链路内复用 /api/projects GET handler）
    status, text = req("GET", f"{base}/api/mobile/projects", token=token)
    check("移动端项目列表 → 200", status == 200, f"实际 {status} {text[:80]}")
    ids = [p.get("id") for p in json.loads(text)] if status == 200 else []
    check("列表包含刚创建的测试项目", project_id in ids, f"共 {len(ids)} 个项目")

    # 3. 鉴权链路
    status, _ = req("POST", murl("meeting/transcript"), body={"content": "片段"})
    check("无 token → 401", status == 401, f"实际 {status}")
    status, _ = req("POST", murl("meeting/transcript"), token="wrong-token", body={"content": "片段"})
    check("错 token → 401", status == 401, f"实际 {status}")
    status, _ = req("GET", murl("stream/questionnaires"), token="wrong-token")
    check("SSE 错 token → 401", status == 401, f"实际 {status}")

    # 4. 片段上行校验链
    status, text = req("POST", murl("meeting/transcript"), token=token, body={"content": "   "})
    check("空内容 → 400", status == 400, f"实际 {status} {text[:80]}")
    status, text = req("POST", murl("meeting/transcript"), token=token,
                       body={"content": "超" * 20001})
    check("超长（>20000 字符）→ 400", status == 400, f"实际 {status}")
    status, _ = req("POST", f"{base}/api/mobile/projects/999999999/meeting/transcript",
                    token=token, body={"content": "片段"})
    check("项目不存在 → 404", status == 404, f"实际 {status}")

    # 5. 正常上行：202 + 落库 + seq 递增
    status, text = req("POST", murl("meeting/transcript"), token=token,
                       body={"content": "自测片段一：客户要求报表导出 Excel"})
    ack1 = json.loads(text) if status == 202 else {}
    check("片段上行 → 202", status == 202, f"实际 {status} {text[:120]}")
    check("应答含 fragmentId/jobId/seq", all(k in ack1 for k in ("fragmentId", "jobId", "seq")),
          f"实际 {ack1}")
    status, text = req("POST", murl("meeting/transcript"), token=token,
                       body={"content": "自测片段二：月度对账单必须准确到分"})
    ack2 = json.loads(text) if status == 202 else {}
    check("第二段 202 且 seq 递增", status == 202 and ack2.get("seq", 0) == ack1.get("seq", 0) + 1,
          f"seq1={ack1.get('seq')} seq2={ack2.get('seq')}")

    # 6. 问卷 SSE 通道建立（无 collecting 轮时连接建立即静默等待，验证 200 + 事件流头）
    r = urllib.request.Request(murl("stream/questionnaires"),
                               headers={"Authorization": f"Bearer {token}"})
    try:
        with urllib.request.urlopen(r, timeout=5) as resp:
            ctype = resp.headers.get("Content-Type", "")
            first = resp.read(64).decode("utf-8", "replace")
            check("SSE 通道建立（200 + text/event-stream）",
                  resp.status == 200 and "text/event-stream" in ctype,
                  f"实际 {resp.status} {ctype}")
            print(f"       SSE 首块数据：{first[:40]!r}（无 collecting 轮时为空是预期）")
    except urllib.error.HTTPError as e:
        check("SSE 通道建立（200 + text/event-stream）", False, f"实际 {e.code}")
    except Exception as e:  # 5 秒读不到数据（无轮次 + ping 15s 间隔）属预期
        check("SSE 通道建立（200 + text/event-stream）", "timed out" in str(e).lower() or "timeout" in str(e).lower(),
              f"异常 {e}")

    # 7. 答卷提交：不存在轮次 → 404
    status, text = req("POST", murl("questionnaires/999999999/submit"), token=token,
                       body={"answers": [{"questionKey": "0", "answer": "甲"}]})
    check("提交不存在轮次 → 404", status == 404, f"实际 {status} {text[:80]}")

    # 8. 访谈模式用例（ADR-018，--mode interview）
    if args.mode == "interview":
        run_interview_suite(base, token)

    print(f"\n测试项目 id={project_id}（保留可人工查看，可经 DELETE /api/projects/{project_id} 软删）")
    print(f"结果：{PASS} 通过 / {FAIL} 失败")
    sys.exit(1 if FAIL else 0)


def run_interview_suite(base, token):
    """访谈模式用例：report 校验链 / 正常上报 / 录音 chunk 幂等 / 题卡历史分页"""
    print("\n── 访谈模式（ADR-018） ──")

    # 8.1 创建 interview 项目与 questionnaire 项目各一
    iv_id = multipart_create_project(base, mode="interview")
    check("创建 interview 项目（201）", iv_id is not None)
    if not iv_id:
        return
    status, text = req("GET", f"{base}/api/projects/{iv_id}")
    check("项目 mode=interview 落库", status == 200 and json.loads(text).get("mode") == "interview",
          f"实际 {text[:120]}")

    def iurl(pid, path):
        return f"{base}/api/mobile/projects/{pid}/{path}"

    seg_ok = {"segments": [
        {"speaker": "用户A", "startSec": 0, "endSec": 15, "text": "这个系统的月产量数据是由谁统计的呢？"},
        {"speaker": "用户B", "startSec": 16, "endSec": 40, "text": "生产部每天记录，月底汇总"},
    ]}

    # 8.2 report 校验链
    status, _ = req("POST", iurl(iv_id, "interview/report"), token=token, body={"segments": []})
    check("空 segments → 400", status == 400, f"实际 {status}")
    status, _ = req("POST", iurl(iv_id, "interview/report"), token=token, body={"segments": [
        {"speaker": "A", "startSec": 20, "endSec": 10, "text": "时间轴倒挂"}]})
    check("startSec >= endSec → 400", status == 400, f"实际 {status}")
    status, _ = req("POST", iurl(iv_id, "interview/report"), token=token, body={"segments": [
        {"speaker": "A", "startSec": 0, "endSec": 181, "text": "超时长"}]})
    check("单段 >180 秒 → 400", status == 400, f"实际 {status}")
    status, _ = req("POST", iurl(iv_id, "interview/report"), token=token, body={"segments": [
        {"speaker": "A", "startSec": 0, "endSec": 10, "text": "x" * 20001}]})
    check("单段 >20000 字符 → 400", status == 400, f"实际 {status}")

    # 8.3 questionnaire 项目打访谈端点 → 400 模式分流
    q_id = multipart_create_project(base)
    if q_id:
        status, text = req("POST", iurl(q_id, "interview/report"), token=token, body=seg_ok)
        check("questionnaire 项目打访谈端点 → 400", status == 400, f"实际 {status} {text[:80]}")

    # 8.4 正常上报：202 + fragmentId/seq/jobId
    status, text = req("POST", iurl(iv_id, "interview/report"), token=token, body=seg_ok)
    ack = json.loads(text) if status == 202 else {}
    check("访谈上报 → 202", status == 202, f"实际 {status} {text[:120]}")
    check("应答含 fragmentId/seq/jobId", all(k in ack for k in ("fragmentId", "seq", "jobId")), f"实际 {ack}")
    status, text = req("POST", iurl(iv_id, "interview/report"), token=token, body={"segments": [
        {"speaker": "用户A", "startSec": 41, "endSec": 60, "text": "追加片段"}]})
    ack2 = json.loads(text) if status == 202 else {}
    check("第二段 202 且 seq 递增", status == 202 and ack2.get("seq", 0) == ack.get("seq", 0) + 1,
          f"seq1={ack.get('seq')} seq2={ack2.get('seq')}")

    # 8.5 录音 chunk 落盘 + seq 幂等覆盖
    url1 = iurl(iv_id, "interview/recording?seq=1&startSec=0&endSec=60")
    status, _ = req("POST", url1, token=token, raw=b"\x1aE\xdf\xa3fake-webm",
                    content_type="application/octet-stream")
    check("录音 chunk 首传 → 202", status == 202, f"实际 {status}")
    status, _ = req("POST", url1, token=token, raw=b"\x1aE\xdf\xa3fake-webm-v2",
                    content_type="application/octet-stream")
    check("同 seq 重传覆盖（幂等）→ 202", status == 202, f"实际 {status}")
    status, _ = req("POST", iurl(iv_id, "interview/recording?seq=2&startSec=0&endSec=121"),
                    token=token, raw=b"x", content_type="application/octet-stream")
    check("chunk >120 秒 → 400", status == 400, f"实际 {status}")
    status, _ = req("POST", iurl(iv_id, "interview/recording?seq=2&startSec=10&endSec=5"),
                    token=token, raw=b"x", content_type="application/octet-stream")
    check("chunk 时间轴倒挂 → 400", status == 400, f"实际 {status}")

    # 8.6 题卡历史（此时无 run 在跑，应为空数组但通道可用）
    status, text = req("GET", iurl(iv_id, "interview/questions"), token=token)
    check("题卡历史 GET → 200", status == 200, f"实际 {status} {text[:80]}")
    if status == 200:
        check("题卡历史为 JSON 数组（无 run 时可为空）", isinstance(json.loads(text), list), f"实际 {text[:80]}")
    status, _ = req("GET", iurl(iv_id, "interview/questions") + "?after=0&limit=200", token=token)
    check("题卡历史 after/limit 参数可用", status == 200, f"实际 {status}")


if __name__ == "__main__":
    main()
