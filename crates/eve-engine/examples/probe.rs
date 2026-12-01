//! 측정 도구: 크롬 엔진(CEF)으로 화면 없이 페이지를 열고 스크린샷·메모리·영상 지표를 잰다 (CI 측정용).
//!
//! ```text
//! probe screenshot <url> <out.png> [--size WxH] [--wait-ms N]
//! probe memory <url>... [--settle-ms N]          → JSON
//! probe memory-of <pid>                            → JSON (다른 브라우저의 프로세스 트리)
//! probe video <page-url> [--seconds N]             → JSON (tests/pages/video.html 이 채운 값)
//! ```
//! CEF 파일은 `CEF_PATH` (없으면 실행 파일 옆).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eve_engine::cef_backend::{CefConfig, CefEngine, subprocess_dispatch};
use eve_engine::procs::{self, ProcKind};
use eve_engine::*;

const LOAD_TIMEOUT: Duration = Duration::from_secs(60);

fn usage() -> ! {
    eprintln!("사용: probe screenshot <url> <out.png> [--size WxH] [--wait-ms N]");
    eprintln!("      probe memory <url>... [--settle-ms N]");
    eprintln!("      probe memory-of <pid>");
    eprintln!("      probe video <page-url> [--seconds N]");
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
    // 시험 영상은 자동 재생해야 한다
    c.extra_switches.push("autoplay-policy=no-user-gesture-required".into());
    c
}

struct Probe {
    e: CefEngine,
    events: Vec<(PageId, PageEvent)>,
    cache: PathBuf,
}

impl Probe {
    fn start() -> Probe {
        let cfg = config();
        let cache = cfg.cache_dir.clone();
        let e = CefEngine::start(cfg, Box::new(|_| {})).unwrap_or_else(|err| {
            eprintln!("{err}");
            std::process::exit(1)
        });
        Probe { e, events: vec![], cache }
    }

    fn pump_for(&mut self, d: Duration) {
        let end = Instant::now() + d;
        while Instant::now() < end {
            self.e.pump();
            self.events.extend(self.e.drain_events());
            std::thread::sleep(Duration::from_millis(5));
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
            std::thread::sleep(Duration::from_millis(5));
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
            std::thread::sleep(Duration::from_millis(5));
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
    for p in &tree {
        let k = match p.kind {
            ProcKind::Browser => "Browser",
            ProcKind::Renderer => "Renderer",
            ProcKind::Gpu => "Gpu",
            ProcKind::Utility => "Utility",
            ProcKind::Other => "Other",
        };
        *by_kind.entry(k).or_default() += p.private_bytes as f64 / 1048576.0;
    }
    let round = |v: f64| (v * 10.0).round() / 10.0;
    serde_json::json!({
        "tabs": tabs,
        "processes": tree.len(),
        "total_private_mb": round(procs::total_private(&tree) as f64 / 1048576.0),
        "by_kind": by_kind.into_iter().map(|(k, v)| (k, round(v))).collect::<BTreeMap<_, _>>(),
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
    let mut pages = vec![];
    for u in &urls {
        pages.push(pr.open(u, (1280, 800)));
    }
    // 실제 브라우저처럼 마지막 탭만 보이고 나머지는 뒤에 있다 (크롬도 뒤 탭은 그리기를 멈춘다)
    if let Some((_, back)) = pages.split_last() {
        for p in back {
            pr.e.set_visible(*p, false);
        }
    }
    pr.pump_for(Duration::from_millis(num(&opts, "settle-ms", 3000)));
    println!("{}", memory_json(std::process::id(), urls.len()));
    pr.finish();
}

fn memory_of(args: &[String]) {
    let [pid] = args else { usage() };
    let pid: u32 = pid.parse().unwrap_or_else(|_| usage());
    println!("{}", memory_json(pid, 0));
}

fn video(args: &[String]) {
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
        _ => usage(),
    }
}
