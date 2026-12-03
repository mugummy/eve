#!/usr/bin/env python3
"""Eve(크롬 엔진)와 크롬을 같은 조건으로 재서 표로 만든다 (계획 1 Task 8, 설계 9).

  python3 tools/bench/compare.py --probe target/release/examples/probe --chrome <크롬 실행 파일> \
      [--eve010 <0.1.0 eve 실행 파일>] [--out docs/bench/<날짜>-<os>.md] [--quick]

- 메모리: 탭 1개, 탭 10개를 열고 잠시 둔 뒤 프로세스 트리의 비공유 메모리 (probe와 같은 규칙: tools 안의 probe memory-of)
- 영상: ffmpeg로 만든 H.264 1080p60, VP9 2160p60 시험 영상을 tests/pages/video.html로 재생 → 끊긴 프레임, 첫 프레임 시간
  (페이지가 결과를 이 스크립트의 작은 서버로 보내므로 브라우저와 상관없이 같은 방법으로 받는다)
- 판정: Eve의 탭 10개 메모리가 크롬보다 많거나, 영상 끊긴 프레임 비율이 크롬보다 1%p 넘게 많거나, 크롬은 재생하는데 Eve는 못 하면 실패 (종료 코드 1)
"""

import argparse
import http.server
import json
import os
import platform
import shutil
import socketserver
import subprocess
import sys
import socket
import tempfile
import threading
import time
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PAGES = ROOT / "tests" / "pages"

# 탭 10개: 로컬 1개 + 실제 사이트 9개 (사이트 사정으로 바뀔 수 있어 매번 같은 목록을 쓴다)
SITES = [
    "{local}/hello.html",
    "https://ko.wikipedia.org/wiki/Rust_(%ED%94%84%EB%A1%9C%EA%B7%B8%EB%9E%98%EB%B0%8D_%EC%96%B8%EC%96%B4)",
    "https://www.naver.com/",
    "https://www.youtube.com/",
    "https://github.com/servo/servo",
    "https://en.wikipedia.org/wiki/Web_browser",
    "https://news.ycombinator.com/",
    "https://developer.mozilla.org/en-US/docs/Web/HTML",
    "https://www.rust-lang.org/",
    "https://www.bbc.com/news",
]
VIDEOS = {
    # 이름: (ffmpeg 인자, 파일, video.html type)
    "h264": (["-s", "1920x1080", "-c:v", "libx264", "-pix_fmt", "yuv420p"], "t264.mp4", 'video/mp4; codecs="avc1.640028"'),
    "vp9": (["-s", "3840x2160", "-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "-b:v", "12M"], "tvp9.webm", 'video/webm; codecs="vp9"'),
    # 영화: 24p를 60Hz 화면에 고르게 (3:2로 번갈아) 내보내는지 — 끊김 수가 아니라 프레임 간격의 흔들림으로 본다
    "h264_24p": (["-r", "24", "-s", "1920x1080", "-c:v", "libx264", "-pix_fmt", "yuv420p"], "t264_24.mp4", 'video/mp4; codecs="avc1.640028"'),
}
# 진단: 디코딩 속도용 H.264 원본 (Annex B). decode.html이 AUD로 프레임을 나눈다
RAW_H264 = (["-s", "1920x1080", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-x264-params", "aud=1", "-f", "h264"], "t264.h264")
# 두 브라우저 모두 이 크기로 페이지를 그린다 (그리는 메모리는 화면 넓이에 비례한다)
VIEW = (1280, 800)
# 사용자 에이전트를 Eve와 똑같이 맞춘다 (화면 없는 크롬은 "HeadlessChrome"을 밝혀 사이트가 가벼운 페이지를 주기도 했다)
_UA_OS = {"Windows": "Windows NT 10.0; Win64; x64", "Darwin": "Macintosh; Intel Mac OS X 10_15_7"}
CHROME_UA = (f"Mozilla/5.0 ({_UA_OS.get(platform.system(), 'X11; Linux x86_64')}) AppleWebKit/537.36 "
             "(KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36")
DROP_TOLERANCE = 0.01  # 크롬보다 1%p까지는 같은 것으로 본다
GAP_SD_TOLERANCE_MS = 2.0  # 24p 프레임 간격 표준편차: 크롬보다 2ms까지는 같은 것으로 본다
# 실제 사이트는 광고·추천이 매번 달라 한 번 잰 값은 흔들린다 (같은 브라우저로 ±20%까지 봤다): 번갈아 여러 번 재고 중앙값으로
ROUNDS = 3
# video.html이 결과를 보낸 뒤 다는 제목 (Eve는 이 제목을 보면 기다림을 끝낸다)
DONE_TITLE = "eve-bench:done"


# ---------- 판정과 표 (시험: tools/bench/test_compare.py) ----------

def _drop_ratio(v):
    return v.get("dropped", 0) / v["total"] if v.get("total") else None


def app_video_args(app, profile, url):
    """실제 Eve 앱(창 있음)으로 측정 페이지를 연다. 페이지가 결과를 보내고 제목을 바꾸면 앱이 끝난다"""
    return [app, "--profile", profile, "--video", url]


def judged_eve(probe, app):
    """판정에 쓸 Eve 결과: 메모리는 측정 도구, 영상은 잰 경우 실제 앱 (사용자가 보는 것)"""
    if not app:
        return probe
    return {"memory": probe.get("memory", {}), "video": app.get("video") or probe.get("video", {})}


def verdict(eve, chrome):
    """Eve가 크롬보다 나쁜 점 목록 (비어 있으면 통과)"""
    problems = []
    e10 = eve.get("memory", {}).get("10", {}).get("total_private_mb")
    c10 = chrome.get("memory", {}).get("10", {}).get("total_private_mb")
    # 0 이하는 측정 실패라 비교하지 않는다
    if e10 is not None and c10 and c10 > 0 and e10 > c10:
        problems.append(f"탭 10개 메모리: Eve {e10} MB > 크롬 {c10} MB")
    for name, cv in chrome.get("video", {}).items():
        ev = eve.get("video", {}).get(name)
        if ev is None:
            continue
        cr, er = _drop_ratio(cv), _drop_ratio(ev)
        if cr is not None and er is None:
            problems.append(f"영상 {name}: Eve에서 재생되지 않음 ({ev.get('error') or '프레임 없음'})")
        elif cr is not None and er > cr + DROP_TOLERANCE + 1e-9:
            problems.append(f"영상 {name}: 끊긴 프레임 Eve {er:.1%} > 크롬 {cr:.1%} + 1%p")
        if name.endswith("24p"):
            es = (ev.get("frames") or {}).get("gap_ms_sd")
            cs = (cv.get("frames") or {}).get("gap_ms_sd")
            if es is not None and cs is not None and es > cs + GAP_SD_TOLERANCE_MS + 1e-9:
                problems.append(f"영상 {name}: 프레임 간격 흔들림 Eve {es} ms > 크롬 {cs} ms + {GAP_SD_TOLERANCE_MS:g} ms")
    return problems


def _video_cell(v):
    if not v:
        return "-"
    if not v.get("total"):
        return f"재생 안 됨 ({v.get('error') or '-'})"
    ff = v.get("first_frame_ms")
    return f"{v['dropped']}/{v['total']} ({_drop_ratio(v):.1%})" + (f", 첫 프레임 {ff} ms" if ff is not None else "")


def table(results):
    names = sorted({n for r in results.values() for n in r.get("video", {})})
    head = "| 대상 | 탭 1개 MB | 탭 10개 MB | " + " | ".join(f"영상 {n} (끊김/전체)" for n in names) + " |"
    sep = "|" + "---|" * (3 + len(names))
    rows = []
    for target, r in results.items():
        m = r.get("memory", {})
        cells = [target, m.get("1", {}).get("total_private_mb", "-"), m.get("10", {}).get("total_private_mb", "-")]
        cells += [_video_cell(r.get("video", {}).get(n)) for n in names]
        rows.append("| " + " | ".join(str(c) for c in cells) + " |")
    return "\n".join([head, sep, *rows])


# ---------- 측정 ----------

class _Handler(http.server.SimpleHTTPRequestHandler):
    results = {}
    log = []  # "메서드 경로 [브라우저]" (진단용)

    def _note(self):
        ua = self.headers.get("User-Agent", "")
        who = "Eve" if "Chrome/158.0.0.0" in ua and "probe" in ua.lower() else ua[-30:]
        _Handler.log.append(f"{self.command} {self.path.split('?')[0]} [{who}]")

    def do_GET(self):
        self._note()
        super().do_GET()

    def __init__(self, *a, **kw):
        super().__init__(*a, directory=str(self.server_root), **kw)

    def do_POST(self):
        self._note()
        n = int(self.headers.get("Content-Length", 0))
        key = self.path.split("/result/", 1)[-1]
        try:
            _Handler.results[key] = json.loads(self.rfile.read(n) or b"{}")
        except json.JSONDecodeError:
            _Handler.results[key] = {"error": "결과를 읽지 못함"}
        self.send_response(204)
        self.end_headers()

    def log_message(self, *a):
        pass


def serve(root):
    """root 폴더를 내놓고 /result/<키> POST를 받는 서버. (주소, 서버)"""
    _Handler.server_root = root
    srv = socketserver.ThreadingTCPServer(("127.0.0.1", 0), _Handler)
    srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{srv.server_address[1]}", srv


def input_rate(args):
    """시험 영상을 만들 때 입력 속도: 출력이 `-r N`이면 N, 아니면 60"""
    return args[args.index("-r") + 1] if "-r" in args else "60"


def make_videos(root, seconds):
    for _, (args, name, _) in VIDEOS.items():
        out = root / name
        if out.exists():
            continue
        src = f"testsrc2=rate={input_rate(args)}"
        cmd = ["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", src, "-t", str(seconds), *args, str(out)]
        subprocess.run(cmd, check=True)
    args, name = RAW_H264
    if not (root / name).exists():
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=rate=60", "-t", str(seconds), *args, str(root / name)], check=True)


def _is_root():
    return hasattr(os, "geteuid") and os.geteuid() == 0


def eve_memory_args(probe, urls, settle_ms, size, until_title=None):
    args = [probe, "memory", *urls, "--settle-ms", str(settle_ms), "--size", f"{size[0]}x{size[1]}"]
    if until_title:
        args += ["--until-title", until_title]
    return args


def median_run(runs):
    """여러 번 잰 것 중 총 메모리가 가운데인 회차 (모든 회차의 총량은 rounds에)"""
    ordered = sorted(runs, key=lambda r: r["total_private_mb"])
    return {**ordered[(len(ordered) - 1) // 2], "rounds": [r["total_private_mb"] for r in runs]}


def diag_env(switches, base=None):
    """진단용: Eve 측정 도구를 이 엔진 스위치로 (빈 문자열이면 기본값). "env:이름=값"이면 환경 변수 하나를 둔다"""
    env = dict(os.environ if base is None else base)
    env.pop("EVE_EXTRA_SWITCHES", None)
    if switches.startswith("env:"):
        name, _, value = switches[4:].partition("=")
        env[name] = value
    elif switches:
        env["EVE_EXTRA_SWITCHES"] = switches
    return env


def probe_memory(probe, urls, settle_ms, size=VIEW, until_title=None, env=None):
    out = subprocess.run(eve_memory_args(probe, urls, settle_ms, size, until_title), capture_output=True, text=True,
                         encoding="utf-8", errors="replace", timeout=900, env=env)
    line = [l for l in out.stdout.splitlines() if l.startswith("{")]
    if not line:
        raise RuntimeError(f"probe memory 실패: {out.stderr[-8000:]}")
    return json.loads(line[-1])


def new_tab_url(port, url):
    """DevTools HTTP로 새 탭을 여는 주소"""
    return f"http://127.0.0.1:{port}/json/new?{urllib.parse.quote(url, safe='/')}"


def _free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def chrome_args(chrome, prof, port, sandbox):
    # 창 있는 크롬 (사용자가 쓰는 그대로). 화면 없는 크롬은 그리기를 덜 해 메모리가 적게 나온다. Linux CI는 xvfb-run으로 화면을 준다
    args = [chrome, "--no-first-run", "--no-default-browser-check", f"--user-data-dir={prof}",
            "--window-position=0,0", "--disable-session-crashed-bubble",
            "--autoplay-policy=no-user-gesture-required", f"--remote-debugging-port={port}",
            f"--window-size={VIEW[0]},{VIEW[1]}", f"--user-agent={CHROME_UA}"]
    if not sandbox:
        args.append("--no-sandbox")
    if platform.system() == "Darwin":
        # 새 프로필의 크롬이 키체인 허락을 기다리느라 페이지를 요청하지 않았다 (Eve 측정 도구도 같은 스위치)
        args.append("--use-mock-keychain")
    return args


def chrome_run(chrome, urls, settle_s, probe, wait_keys=(), max_wait=90):
    """크롬을 띄워 urls를 탭으로 열고, settle_s초 뒤 프로세스 트리 메모리.
    첫 주소만 명령줄로 주고 나머지는 DevTools(/json/new)로 연다 (화면 없는 크롬은 주소를 여럿 주면 끝나 버렸다)"""
    prof = tempfile.mkdtemp(prefix="eve-bench-chrome-")
    port = _free_port()
    # Eve와 같은 조건: 루트이거나 EVE_NO_SANDBOX면 둘 다 샌드박스 없이 (Ubuntu 24.04 러너는 사용자 네임스페이스를 막는다)
    args = chrome_args(chrome, prof, port, sandbox=not (_is_root() or os.environ.get("EVE_NO_SANDBOX")))
    args += ["--enable-logging", "--v=0"]  # 프로필 폴더의 chrome_debug.log (진단용)
    p = subprocess.Popen([*args, urls[0]], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for u in urls[1:]:
            for _ in range(50):
                try:
                    urllib.request.urlopen(urllib.request.Request(new_tab_url(port, u), method="PUT"), timeout=5).read()
                    time.sleep(0.2)  # probe와 같은 간격
                    break
                except OSError:
                    time.sleep(0.2)
        time.sleep(settle_s)
        # 페이지가 결과를 보내는 경우: 도착할 때까지 기다린다 (Windows CI는 크롬이 처음 켜지는 데 오래 걸려, 정해진 시간만 기다리면 결과가 오기 전에 꺼졌다)
        if wait_keys:
            got = wait_results(list(wait_keys), max_wait)
            if not all(got.values()):
                # 진단: 크롬이 실제로 연 탭들과 로그
                try:
                    tabs = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=5).read())
                    print("크롬 탭:", [(t.get("type"), t.get("url", "")[:80]) for t in tabs], file=sys.stderr)
                except OSError as e:
                    print(f"크롬 DevTools에 연결하지 못함: {e}", file=sys.stderr)
                log = Path(prof) / "chrome_debug.log"
                if log.exists():
                    print("크롬 로그 끝:", *log.read_text(errors="replace").splitlines()[-25:], sep="\n  ", file=sys.stderr)
        if p.poll() is not None:
            raise RuntimeError(f"크롬이 먼저 끝남 (종료 코드 {p.returncode})")
        out = subprocess.run([probe, "memory-of", str(p.pid)], capture_output=True, text=True, timeout=60)
        return json.loads(out.stdout.strip().splitlines()[-1])
    finally:
        _kill_tree(p)
        shutil.rmtree(prof, ignore_errors=True)


def _kill_tree(p):
    """크롬과 그 자식들을 모두 끈다. Windows에서 terminate는 chrome.exe만 끄고 렌더러는 남아,
    다음 측정 중에도 CPU·메모리를 쓰고, 번호가 다시 쓰이면 다른 브라우저의 자식으로 세어질 수 있었다"""
    if platform.system() == "Windows":
        subprocess.run(["taskkill", "/PID", str(p.pid), "/T", "/F"], capture_output=True)
    else:
        p.terminate()
    try:
        p.wait(10)
    except subprocess.TimeoutExpired:
        p.kill()
        p.wait(10)
    time.sleep(1)  # 자식들이 끝날 시간


def chrome_viewport(chrome, base, probe):
    """창 있는 크롬에서 페이지가 실제로 그려지는 크기 (창 크기에서 탭·주소창을 뺀 것)"""
    url = f"{base}/viewport.html?" + urllib.parse.urlencode({"report": f"{base}/result/viewport"})
    chrome_run(chrome, [url], 2, probe, wait_keys=["viewport"])
    return viewport_from(_Handler.results.get("viewport"))


def viewport_from(v):
    if not v or "w" not in v or "h" not in v:
        raise RuntimeError("크롬이 페이지 크기를 보내지 않았습니다 (요청 기록: " + ", ".join(_Handler.log[-20:]) + ")")
    return (int(v["w"]), int(v["h"]))


def eve010_memory(eve, url):
    out = subprocess.run([eve, "--measure", "--timeout", "90", url], capture_output=True, text=True, timeout=300)
    for l in out.stdout.splitlines():
        if "MB" in l and ("합계" in l or "total" in l.lower()):
            return l.strip()
    return out.stdout.strip().splitlines()[-1] if out.stdout.strip() else "실패"


def video_urls(base, key, seconds):
    out = {}
    for name, (_, f, typ) in VIDEOS.items():
        q = urllib.parse.urlencode({"src": f"{base}/{f}", "type": typ, "seconds": seconds, "report": f"{base}/result/{key}-{name}"})
        out[name] = f"{base}/video.html?{q}"
    return out


def wait_results(keys, timeout):
    end = time.time() + timeout
    while time.time() < end and not all(k in _Handler.results for k in keys):
        time.sleep(0.5)
    return {k: _Handler.results.get(k) for k in keys}


def main():
    # Windows 콘솔(cp1252)에서도 한글 표를 출력할 수 있게
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--probe", required=True)
    ap.add_argument("--chrome", required=True)
    ap.add_argument("--eve010")
    ap.add_argument("--out")
    ap.add_argument("--quick", action="store_true", help="탭 3개, 영상 4초 (시험용)")
    ap.add_argument("--app", help="실제 Eve 앱(창 있음)으로도 영상을 잰다 (판정은 이것으로)")
    ap.add_argument("--diag-app", action="append", default=[], metavar="SWITCHES",
                    help="진단: 실제 앱의 영상을 이 설정으로 다시 잰다 (--diag-video와 같은 형식). 판정에는 넣지 않는다")
    ap.add_argument("--diag-decode", action="store_true", help="진단: H.264 소프트웨어 디코딩 속도 (WebCodecs, 두 브라우저)")
    ap.add_argument("--diag-video", action="append", default=[], metavar="SWITCHES",
                    help="진단: Eve 영상을 이 엔진 스위치로 다시 잰다 (여러 번, 빈 값은 기본값). 판정에는 넣지 않는다")
    a = ap.parse_args()

    work = Path(tempfile.mkdtemp(prefix="eve-bench-"))
    for f in PAGES.iterdir():
        shutil.copy(f, work / f.name)
    seconds = 4 if a.quick else 10
    make_videos(work, seconds + 2)
    base, _srv = serve(work)
    sites = [s.format(local=base) for s in SITES]
    many = sites[:3] if a.quick else sites
    settle = 3000 if a.quick else 15000

    results = {"Eve (CEF)": {"memory": {}, "video": {}}, "Chrome": {"memory": {}, "video": {}}}
    view = chrome_viewport(a.chrome, base, a.probe)
    print(f"크롬의 페이지 크기: {view[0]}x{view[1]} (Eve도 이 크기로)", file=sys.stderr)
    rounds = 1 if a.quick else ROUNDS
    for tabs, urls in [("1", sites[:1]), ("10", many)]:
        eve_runs, chrome_runs = [], []
        for _ in range(rounds):  # 번갈아: 시간에 따라 바뀌는 사이트 내용이 두 브라우저에 고르게 가게
            eve_runs.append(probe_memory(a.probe, urls, settle, view))
            chrome_runs.append(chrome_run(a.chrome, urls, settle / 1000, a.probe))
        results["Eve (CEF)"]["memory"][tabs] = median_run(eve_runs)
        results["Chrome"]["memory"][tabs] = median_run(chrome_runs)
    for target in results:
        m = results[target]["memory"]["10"]
        print(f"{target} 탭 10개 회차별 MB {m['rounds']}, 가운데 회차 프로세스:", file=sys.stderr)
        for kind, exe, mb in m.get("list", []):
            print(f"  {kind:9} {exe:28} {mb:8.1f}", file=sys.stderr)

    def app_videos(key, env, label):
        got_all = {}
        for name, url in video_urls(base, key, seconds).items():
            k = f"{key}-{name}"
            _Handler.results.pop(k, None)
            prof = tempfile.mkdtemp(prefix="eve-bench-app-")
            try:
                out = subprocess.run(app_video_args(a.app, prof, url), capture_output=True, text=True,
                                     encoding="utf-8", errors="replace", timeout=180, env=env)
                loop_line = [l for l in out.stderr.splitlines() if "영상 측정 루프" in l]
                print(f"{label} 영상 {name}: {loop_line[-1] if loop_line else '루프 통계 없음'}", file=sys.stderr)
                if out.returncode != 0:
                    print(f"{label} 영상 {name}: 종료 코드 {out.returncode}\n{out.stderr[-3000:]}", file=sys.stderr)
            finally:
                shutil.rmtree(prof, ignore_errors=True)
            got = wait_results([k], 10)[k]
            got_all[name] = got or {"error": "결과가 오지 않음", "total": 0}
            print(f"{label} 영상 {name}: {_video_cell(got)}, 프레임 {(got or {}).get('frames')}", file=sys.stderr)
        return got_all

    if a.app:
        results["Eve 앱 (창)"] = {"memory": {}, "video": app_videos("app", None, "Eve 앱 (창)")}
        for switches in a.diag_app:
            app_videos("appdiag", diag_env(switches), f"진단 앱 [{switches or '기본'}]")

    for target, key in [("Eve (CEF)", "eve"), ("Chrome", "chrome")]:
        urls = video_urls(base, key, seconds)
        for name, url in urls.items():
            k = f"{key}-{name}"
            if target == "Eve (CEF)":
                # 크롬처럼 결과가 올 때까지 (최대 90초) 기다린다: Windows는 첫 시작이 느려 정해진 시간으로는 모자랐다
                run = probe_memory(a.probe, [url], 90_000, until_title=DONE_TITLE)
                print(f"Eve 영상 {name} 화면 경로: {run.get('frames')}", file=sys.stderr)
            else:
                chrome_run(a.chrome, [url], seconds, a.probe, wait_keys=[k])
            got = wait_results([k], 10)[k]
            results[target]["video"][name] = got or {"error": "결과가 오지 않음", "total": 0}
            print(f"{target} 영상 {name} 프레임: {(got or {}).get('frames')}", file=sys.stderr)

    for switches in a.diag_video:
        for name, url in video_urls(base, "diag", seconds).items():
            k = f"diag-{name}"
            _Handler.results.pop(k, None)
            run = probe_memory(a.probe, [url], 90_000, until_title=DONE_TITLE, env=diag_env(switches))
            got = wait_results([k], 10)[k]
            print(f"진단 영상 {name} [{switches or '기본'}]: {_video_cell(got)}, 화면 경로 {run.get('frames')}", file=sys.stderr)

    if a.diag_decode:
        for target, key in [("Eve (CEF)", "eve"), ("Chrome", "chrome")]:
            k = f"decode-{key}"
            q = urllib.parse.urlencode({"src": f"{base}/{RAW_H264[1]}", "report": f"{base}/result/{k}"})
            url = f"{base}/decode.html?{q}"
            if key == "eve":
                probe_memory(a.probe, [url], 120_000, until_title=DONE_TITLE)
            else:
                chrome_run(a.chrome, [url], 2, a.probe, wait_keys=[k], max_wait=120)
            got = wait_results([k], 10)[k]
            print(f"진단 H.264 디코딩 속도 [{target}]: {got}", file=sys.stderr)

    extra = ""
    if a.eve010:
        extra = f"\n0.1.0 (Servo), hello.html: {eve010_memory(a.eve010, sites[0])}\n"

    problems = verdict(judged_eve(results["Eve (CEF)"], results.get("Eve 앱 (창)")), results["Chrome"])
    report = "\n".join([
        f"# 측정 {time.strftime('%Y-%m-%d')} · {platform.system()} {platform.machine()}",
        "",
        f"탭 10개 = {len(many)}개 페이지, 영상 {seconds}초, 메모리는 프로세스 트리의 비공유(private) 메모리, "
        f"페이지 크기 {view[0]}x{view[1]} (창 있는 크롬의 실제 페이지 영역, Eve도 같게)",
        "",
        table(results),
        extra,
        "## 판정",
        *(["- 통과: 크롬보다 나쁘지 않음"] if not problems else [f"- 실패: {p}" for p in problems]),
        "",
        "```json",
        json.dumps(results, ensure_ascii=False, indent=1),
        "```",
    ])
    print(report)
    print("서버 요청 기록 (마지막 30개):", *_Handler.log[-30:], sep="\n  ", file=sys.stderr)
    if a.out:
        Path(a.out).parent.mkdir(parents=True, exist_ok=True)
        Path(a.out).write_text(report + "\n", encoding="utf-8")
    shutil.rmtree(work, ignore_errors=True)
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main()
