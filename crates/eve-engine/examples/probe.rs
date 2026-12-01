//! 측정 도구: 크롬 엔진(CEF)으로 화면 없이 페이지를 열고 스크린샷·메모리·영상 지표를 잰다 (CI 측정용).
//!
//! ```text
//! probe screenshot <url> <out.png> [--size WxH] [--wait-ms N]
//! probe memory <url>... [--settle-ms N] [--size WxH] → JSON
//! probe memory-of <pid>                            → JSON (다른 브라우저의 프로세스 트리)
//! probe video <page-url> [--seconds N]             → JSON (tests/pages/video.html 이 채운 값)
//! probe eval <url> <js> [--seconds N]              → JSON (페이지를 열고 N초 뒤 스크립트 결과)
//! ```
//! CEF 파일은 `CEF_PATH` (없으면 실행 파일 옆).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eve_engine::cef_backend::{CefConfig, CefEngine, subprocess_dispatch};
use eve_engine::procs::{self, ProcKind};
use eve_engine::pump::{HighResTimer, PumpClock};
use eve_engine::*;

const LOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// 엔진의 알림이 없어도 이만큼마다 돌린다. CEF는 미뤄 둔 일(다음 화면 등)을 다 알리지 않아, CEF 권장값 33ms로는
/// 화면이 30fps로 굳어 4K60 VP9에서 프레임이 47~86개씩 떨어지는 회차가 생겼다 (4ms: 2~9개, 예전 5ms 폴링과 같거나 낫다).
/// 앱(계획 2)은 화면 주사율에 맞춰 직접 다음 화면을 부른다 (external begin frame)
const PUMP_MAX_IDLE: Duration = Duration::from_millis(4);

fn usage() -> ! {
    eprintln!("사용: probe screenshot <url> <out.png> [--size WxH] [--wait-ms N]");
    eprintln!("      probe memory <url>... [--settle-ms N] [--size WxH] [--until-title T]");
    eprintln!("      probe memory-of <pid>");
    eprintln!("      probe video <page-url> [--seconds N]");
    eprintln!("      probe eval <url> <js> [--seconds N]");
    std::process::exit(2);
}

/// `--이름 값` 옵션을 떼어 내고 나머지 인자를 돌려준다
fn split_opts(args: &[String]) -> (Vec<String>, BTreeMap<String, String>) {
    let mut rest = vec![];
    let mut opts = BTreeMap::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(k) = a.strip_prefix("--") {
            opts.insert(k.to_string(), it.next().cloned().unwrap_or_default());
        } else {
            rest.push(a.clone());
        }
    }
    (rest, opts)
}

fn num(opts: &BTreeMap<String, String>, k: &str, default: u64) -> u64 {
    opts.get(k).and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn config() -> CefConfig {
    let cache = std::env::temp_dir().join(format!("eve-probe-{}", std::process::id()));
    let mut c = CefConfig::new(cache);
    c.gpu = false;
    c.cef_dir = std::env::var_os("CEF_PATH").map(PathBuf::from);
    #[cfg(target_os = "linux")]
    {
        // 루트로 도는 CI 컨테이너는 크로미움 샌드박스를 쓸 수 없다
        use std::os::unix::fs::MetadataExt;
        let root = std::fs::metadata("/proc/self").map(|m| m.uid() == 0).unwrap_or(false);
        if root || std::env::var_os("EVE_NO_SANDBOX").is_some() {
            c.sandbox = false;
        }
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            c.extra_switches.push("ozone-platform=headless".into());
        }
    }
    // 시험 영상은 자동 재생해야 한다. 메모리 측정은 사용자와 같은 기본 정책으로 (EVE_AUTOPLAY=1일 때만 허용)
    if std::env::var_os("EVE_AUTOPLAY").is_some() {
        c.extra_switches.push("autoplay-policy=no-user-gesture-required".into());
    }
    // 실험용: EVE_EXTRA_SWITCHES="a b=c" (공백으로 구분)
    if let Ok(extra) = std::env::var("EVE_EXTRA_SWITCHES") {
        c.extra_switches.extend(extra.split_whitespace().map(String::from));
    }
    if std::env::var_os("EVE_NO_DEFAULT_SWITCHES").is_some() {
        c.extra_switches.retain(|s| !eve_engine::cef_backend::DEFAULT_SWITCHES.contains(&s.as_str()));
    }
    c
}

struct Probe {
    e: CefEngine,
    /// 엔진이 원할 때 정확히 돌린다 (앱과 같은 방식: 일정 간격 폴링은 화면 갱신을 흔든다)
    clock: PumpClock,
    /// Windows 타이머 1ms (기본 15.6ms면 펌프가 한 틱씩 늦는다)
    _timer: HighResTimer,
    events: Vec<(PageId, PageEvent)>,
    cache: PathBuf,
}

impl Probe {
    fn start() -> Probe {
        let cfg = config();
        let cache = cfg.cache_dir.clone();
        let clock = PumpClock::new(PUMP_MAX_IDLE);
        let c = clock.clone();
        let e = CefEngine::start(cfg, Box::new(move |d| c.request(d))).unwrap_or_else(|err| {
            eprintln!("{err}");
            std::process::exit(1)
        });
        Probe { e, clock, _timer: HighResTimer::new(), events: vec![], cache }
    }

    fn pump_for(&mut self, d: Duration) {
        let end = Instant::now() + d;
        while Instant::now() < end {
            self.e.pump();
            self.events.extend(self.e.drain_events());
            self.clock.wait(end);
        }
    }

    fn pump_until_title(&mut self, title: &str, max: Duration) {
        let end = Instant::now() + max;
        while Instant::now() < end {
            self.e.pump();
            self.events.extend(self.e.drain_events());
            if self.events.iter().any(|(_, ev)| matches!(ev, PageEvent::TitleChanged(t) if t == title)) {
                return;
            }
            self.clock.wait(end);
        }
    }

    fn open(&mut self, url: &str, size: (u32, u32)) -> PageId {
        let p = self.e.create_page(url, size, 1.0);
        let start = Instant::now();
        loop {
            self.e.pump();
            self.events.extend(self.e.drain_events());
            if self.events.iter().any(|(id, ev)| *id == p && matches!(ev, PageEvent::LoadState { loading: false, .. }))
            {
                return p;
            }
            if start.elapsed() > LOAD_TIMEOUT {
                eprintln!("{}초 안에 열리지 않음: {url}", LOAD_TIMEOUT.as_secs());
                std::process::exit(1);
            }
            self.clock.wait(Instant::now() + Duration::from_secs(1));
        }
    }

    fn eval(&mut self, p: PageId, js: &str) -> Result<serde_json::Value, String> {
        let t = self.e.eval(p, js);
        let start = Instant::now();
        loop {
            self.e.pump();
            if let Some((_, r)) = self.e.drain_evals().into_iter().find(|(k, _)| *k == t) {
                return r;
            }
            if start.elapsed() > Duration::from_secs(30) {
                return Err("스크립트 결과가 오지 않음".into());
            }
            self.clock.wait(Instant::now() + Duration::from_secs(1));
        }
    }

    fn finish(self) {
        let cache = self.cache.clone();
        self.e.shutdown();
        let _ = std::fs::remove_dir_all(cache);
    }
}

/// 프로세스 트리의 비공유 메모리를 JSON으로
fn memory_json(root: u32, tabs: usize) -> serde_json::Value {
    let tree = procs::process_tree(root);
    let mut by_kind: BTreeMap<&str, f64> = BTreeMap::new();
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for p in &tree {
        let k = match p.kind {
            ProcKind::Browser => "Browser",
            ProcKind::Renderer => "Renderer",
            ProcKind::Gpu => "Gpu",
            ProcKind::Utility => "Utility",
            ProcKind::Other => "Other",
        };
        *by_kind.entry(k).or_default() += p.private_bytes as f64 / 1048576.0;
        *counts.entry(k).or_default() += 1;
    }
    let round = |v: f64| (v * 10.0).round() / 10.0;
    let mut sorted: Vec<&procs::ProcInfo> = tree.iter().collect();
    sorted.sort_by_key(|p| std::cmp::Reverse(p.private_bytes));
    let list: Vec<serde_json::Value> = sorted
        .iter()
        .map(|p| serde_json::json!([format!("{:?}", p.kind), p.exe, round(p.private_bytes as f64 / 1048576.0)]))
        .collect();
    serde_json::json!({
        "tabs": tabs,
        "processes": tree.len(),
        "total_private_mb": round(procs::total_private(&tree) as f64 / 1048576.0),
        "by_kind": by_kind.into_iter().map(|(k, v)| (k, round(v))).collect::<BTreeMap<_, _>>(),
        "counts": counts,
        // 진단: 프로세스마다 종류·실행 파일·MB (큰 것부터)
        "list": list,
    })
}

fn screenshot(args: &[String]) {
    let (rest, opts) = split_opts(args);
    let [url, out] = rest.as_slice() else { usage() };
    let size = opts
        .get("size")
        .and_then(|s| s.split_once('x'))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or((960, 540));
    let mut pr = Probe::start();
    let p = pr.open(url, size);
    pr.pump_for(Duration::from_millis(num(&opts, "wait-ms", 1000)));
    // 기다리는 동안 온 화면 중 마지막 것, 없으면 다시 그리게 하고 기다린다
    let mut frame = pr.e.take_frame(p);
    if frame.is_none() {
        pr.e.resize(p, size, 1.0);
        pr.pump_for(Duration::from_millis(500));
        frame = pr.e.take_frame(p);
    }
    match frame {
        Some(Frame::Cpu { rgba, width, height }) => {
            image::save_buffer(out, &rgba, width, height, image::ColorType::Rgba8).unwrap_or_else(|e| {
                eprintln!("PNG 저장 실패: {e}");
                std::process::exit(1)
            });
            println!("{out} {width}x{height}");
        }
        _ => {
            eprintln!("화면을 받지 못했습니다");
            std::process::exit(1);
        }
    }
    pr.finish();
}

fn memory(args: &[String]) {
    let (urls, opts) = split_opts(args);
    if urls.is_empty() {
        usage();
    }
    let mut pr = Probe::start();
    let size = opts
        .get("size")
        .and_then(|s| s.split_once('x'))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or((1280, 800));
    // 크롬과 같은 방법: 탭을 기다리지 않고 차례로 열고(새 탭이 앞, 이전 탭은 뒤로), 마지막 탭을 연 뒤 같은 시간만큼 둔다
    let mut pages: Vec<PageId> = vec![];
    for u in &urls {
        if let Some(prev) = pages.last() {
            pr.e.set_visible(*prev, false);
        }
        pages.push(pr.e.create_page(u, size, 1.0));
        pr.pump_for(Duration::from_millis(200));
    }
    let settle = Duration::from_millis(num(&opts, "settle-ms", 3000));
    match opts.get("until-title") {
        // 페이지가 이 제목을 달면 (결과를 보냈다는 뜻) 기다림을 일찍 끝낸다. settle-ms는 최대 시간
        Some(t) => pr.pump_until_title(t, settle),
        None => pr.pump_for(settle),
    }
    println!("{}", memory_json(std::process::id(), urls.len()));
    pr.finish();
}

fn memory_of(args: &[String]) {
    let [pid] = args else { usage() };
    let pid: u32 = pid.parse().unwrap_or_else(|_| usage());
    println!("{}", memory_json(pid, 0));
}

fn video(args: &[String]) {
    // SAFETY: 엔진을 시작하기 전, 스레드가 하나뿐일 때 설정한다
    unsafe { std::env::set_var("EVE_AUTOPLAY", "1") };
    let (rest, opts) = split_opts(args);
    let [url] = rest.as_slice() else { usage() };
    let mut pr = Probe::start();
    let p = pr.open(url, (1280, 720));
    pr.pump_for(Duration::from_secs(num(&opts, "seconds", 8)));
    match pr.eval(p, "window.__eveVideo") {
        Ok(v) => println!("{v}"),
        Err(e) => {
            eprintln!("측정값을 읽지 못했습니다: {e}");
            std::process::exit(1);
        }
    }
    pr.finish();
}

fn eval_cmd(args: &[String]) {
    let (rest, opts) = split_opts(args);
    let [url, js] = rest.as_slice() else { usage() };
    let mut pr = Probe::start();
    let p = pr.open(url, (1280, 800));
    pr.pump_for(Duration::from_secs(num(&opts, "seconds", 0)));
    match pr.eval(p, js) {
        Ok(v) => println!("{v}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
    pr.finish();
}

fn main() {
    if let Some(code) = subprocess_dispatch() {
        std::process::exit(code);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else { usage() };
    match cmd.as_str() {
        "screenshot" => screenshot(rest),
        "memory" => memory(rest),
        "memory-of" => memory_of(rest),
        "video" => video(rest),
        "eval" => eval_cmd(rest),
        _ => usage(),
    }
}
