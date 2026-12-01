//! 크롬 엔진(CEF) 연기 시험. CEF는 같은 실행 파일을 하위 프로세스로 다시 실행하므로 시험 틀(harness)을 쓰지 않고
//! 직접 `main`에서 하위 프로세스를 먼저 가른 뒤, 한 프로세스에서 엔진 하나로 시험을 차례로 돌린다.
//!
//! 실행: `CEF_PATH=… LD_LIBRARY_PATH=$CEF_PATH cargo test -p eve-engine --features cef --test cef_smoke`

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eve_engine::cef_backend::{CefConfig, CefEngine, subprocess_dispatch};
use eve_engine::*;

const WAIT: Duration = Duration::from_secs(20);

struct H {
    e: CefEngine,
    events: Vec<(PageId, PageEvent)>,
    evals: Vec<(EvalTicket, Result<serde_json::Value, String>)>,
    server: String,
    dispatch: Option<i32>,
}

impl H {
    fn pump_until(&mut self, what: &str, mut done: impl FnMut(&mut H) -> bool) {
        let start = Instant::now();
        loop {
            self.e.pump();
            self.events.extend(self.e.drain_events());
            self.evals.extend(self.e.drain_evals());
            if done(self) {
                return;
            }
            assert!(start.elapsed() < WAIT, "{what}: {}초 안에 일어나지 않음", WAIT.as_secs());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn eval_wait(&mut self, p: PageId, js: &str) -> Result<serde_json::Value, String> {
        let t = self.e.eval(p, js);
        let mut out = None;
        self.pump_until(&format!("eval {js}"), |h| {
            if let Some(i) = h.evals.iter().position(|(k, _)| *k == t) {
                out = Some(h.evals.remove(i).1);
                true
            } else {
                false
            }
        });
        out.unwrap()
    }

    fn open_loaded(&mut self, url: &str) -> PageId {
        let p = self.e.create_page(url, (800, 600), 1.0);
        self.pump_until(&format!("load {url}"), |h| {
            h.events.iter().any(|(id, ev)| *id == p && matches!(ev, PageEvent::LoadState { loading: false, .. }))
        });
        p
    }
}

fn pages_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/pages")
}

/// 시험용 HTTP 서버: /img.html, /ok.png, /blocked.png
fn start_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        // 1x1 PNG
        let png: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0,
            1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8,
            0xCF, 0xC0, 0xF0, 0x1F, 0, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0, 0, 0, 0, 0x49, 0x45, 0x4E,
            0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        for mut s in listener.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (ctype, body): (&str, Vec<u8>) = if path.ends_with(".png") {
                ("image/png", png.to_vec())
            } else {
                (
                    "text/html; charset=utf-8",
                    b"<!doctype html><title>img</title><img id=a src=ok.png><img id=b src=blocked.png>".to_vec(),
                )
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    format!("http://{addr}")
}

fn subprocess_dispatch_returns_none_for_browser_process(h: &mut H) {
    assert_eq!(h.dispatch, None);
}

fn loads_local_page_and_reports_title(h: &mut H) {
    let url = format!("file://{}", pages_dir().join("hello.html").canonicalize().unwrap().display());
    let p = h.open_loaded(&url);
    h.pump_until("title", |h| {
        h.events.iter().any(|(id, ev)| *id == p && *ev == PageEvent::TitleChanged("Eve 렌더링 확인".into()))
    });
    h.e.close_page(p);
}

fn eval_returns_json(h: &mut H) {
    let p = h.open_loaded("data:text/html;charset=utf-8,<title>Eve 렌더링 확인</title>");
    assert_eq!(h.eval_wait(p, "1+2"), Ok(serde_json::json!(3)));
    assert_eq!(h.eval_wait(p, "document.title"), Ok(serde_json::json!("Eve 렌더링 확인")));
    h.e.close_page(p);
}

fn eval_error_is_err(h: &mut H) {
    let p = h.open_loaded("data:text/html,<p>x");
    let r = h.eval_wait(p, "throw new Error('eve-boom')");
    assert!(matches!(&r, Err(m) if m.contains("eve-boom")), "{r:?}");
    h.e.close_page(p);
}

fn eval_results_match_their_tickets(h: &mut H) {
    let p = h.open_loaded("data:text/html,<p>x");
    let t1 = h.e.eval(p, "1");
    let t2 = h.e.eval(p, "new Promise(r => setTimeout(() => r(2), 300))");
    let t3 = h.e.eval(p, "3");
    h.pump_until("three evals", |h| [t1, t2, t3].iter().all(|t| h.evals.iter().any(|(k, _)| k == t)));
    for (t, want) in [(t1, 1), (t2, 2), (t3, 3)] {
        let got = &h.evals.iter().find(|(k, _)| *k == t).unwrap().1;
        assert_eq!(got, &Ok(serde_json::json!(want)));
    }
    h.evals.clear();
    h.e.close_page(p);
}

fn request_filter_blocks(h: &mut H) {
    h.e.set_request_filter(Arc::new(|r: &RequestInfo| {
        if r.url.contains("blocked.png") { RequestVerdict::Block } else { RequestVerdict::Allow }
    }));
    let url = format!("{}/img.html", h.server);
    let p = h.open_loaded(&url);
    let js = "new Promise(r => { const f = () => (a.complete && b.complete) ? r([a.naturalWidth, b.naturalWidth]) : setTimeout(f, 50); f(); })";
    assert_eq!(h.eval_wait(p, js), Ok(serde_json::json!([1, 0])));
    h.e.set_request_filter(Arc::new(|_: &RequestInfo| RequestVerdict::Allow));
    h.e.close_page(p);
}

fn console_message_arrives(h: &mut H) {
    let p = h.open_loaded("data:text/html,<p>x");
    let _ = h.eval_wait(p, "console.warn('eve-test')");
    h.pump_until("console", |h| {
        h.events.iter().any(|(id, ev)| {
            *id == p && matches!(ev, PageEvent::Console { level: ConsoleLevel::Warn, text } if text == "eve-test")
        })
    });
    h.e.close_page(p);
}

/// 다음 CPU 화면을 기다린다
fn next_cpu_frame(h: &mut H, p: PageId) -> (Vec<u8>, u32, u32) {
    let mut got = None;
    h.pump_until("frame", |h| {
        if let Some(Frame::Cpu { rgba, width, height }) = h.e.take_frame(p) {
            got = Some((rgba, width, height));
            true
        } else {
            false
        }
    });
    got.unwrap()
}

fn software_fallback_frame_is_not_blank(h: &mut H) {
    let url = format!("file://{}", pages_dir().join("hello.html").canonicalize().unwrap().display());
    let p = h.open_loaded(&url);
    // 처음 몇 장은 아직 그리는 중일 수 있다: 흰색이 아닌 픽셀이 1%를 넘는 화면이 2초 안에 와야 한다
    let start = Instant::now();
    loop {
        let (rgba, w, hh) = next_cpu_frame(h, p);
        assert_eq!((w, hh), (800, 600));
        assert_eq!(rgba.len(), (w * hh * 4) as usize);
        let non_white = rgba.chunks(4).filter(|px| px[0] < 240 || px[1] < 240 || px[2] < 240).count();
        if non_white * 100 > (w * hh) as usize {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "화면이 비어 있음");
    }
    h.e.close_page(p);
}

fn frame_size_follows_resize(h: &mut H) {
    let p = h.open_loaded("data:text/html,<body style=background:red>");
    let _ = next_cpu_frame(h, p);
    h.e.resize(p, (640, 360), 1.0);
    let start = Instant::now();
    loop {
        let (_, w, hh) = next_cpu_frame(h, p);
        if (w, hh) == (640, 360) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "크기가 바뀌지 않음: {w}x{hh}");
    }
    h.e.close_page(p);
}

fn zero_size_does_not_hang(h: &mut H) {
    let p = h.open_loaded("data:text/html,<body style=background:blue>");
    h.e.resize(p, (0, 0), 1.0);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        h.e.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.e.resize(p, (320, 200), 1.0);
    let (_, w, hh) = next_cpu_frame(h, p);
    assert!(w >= 1 && hh >= 1);
    h.e.close_page(p);
}

fn renderers() -> usize {
    procs::process_tree(std::process::id()).iter().filter(|p| p.kind == procs::ProcKind::Renderer).count()
}

fn closing_page_ends_its_renderer(h: &mut H) {
    // 127.0.0.1과 localhost는 서로 다른 사이트라 렌더러가 따로 뜬다
    let a = h.open_loaded(&format!("{}/img.html", h.server));
    let b = h.open_loaded(&h.server.replace("127.0.0.1", "localhost"));
    let mut before = 0;
    h.pump_until("renderers >= 2", |_| {
        before = renderers();
        before >= 2
    });
    h.e.close_page(b);
    h.pump_until("renderer ended", |_| renderers() < before);
    h.e.close_page(a);
}

/// glibc의 메모리 구역(arena) 수. `malloc_info`가 구역마다 `<heap nr=…>`를 하나씩 적는다
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn glibc_arenas() -> usize {
    let path = std::env::temp_dir().join(format!("eve-malloc-info-{}.xml", std::process::id()));
    let c = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    // SAFETY: 열고 닫는 FILE은 이 함수 안에서만 쓴다
    unsafe {
        let f = libc::fopen(c.as_ptr(), c"w".as_ptr());
        assert!(!f.is_null());
        libc::malloc_info(0, f);
        libc::fclose(f);
    }
    let xml = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(path);
    xml.matches("<heap nr=").count()
}

/// Linux: CEF는 크롬의 할당기(PartitionAlloc) 대신 glibc malloc을 쓴다. 스레드마다 구역이 생기면 해제한 메모리가
/// 운영체제로 돌아가지 않아 크롬보다 메모리를 더 쓴다 → 구역을 하나로 (`subprocess_dispatch`가 모든 프로세스에서 설정)
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn allocator_keeps_one_arena(h: &mut H) {
    let p = h.open_loaded(&format!("{}/img.html", h.server));
    let threads = std::fs::read_dir("/proc/self/task").unwrap().count();
    assert!(threads > 4, "CEF 스레드가 돌고 있어야 의미가 있다 ({threads})");
    assert_eq!(glibc_arenas(), 1);
    h.e.close_page(p);
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn allocator_keeps_one_arena(_h: &mut H) {}

type Case = (&'static str, fn(&mut H));

fn cases() -> Vec<Case> {
    vec![
        ("subprocess_dispatch_returns_none_for_browser_process", subprocess_dispatch_returns_none_for_browser_process),
        ("loads_local_page_and_reports_title", loads_local_page_and_reports_title),
        ("eval_returns_json", eval_returns_json),
        ("eval_error_is_err", eval_error_is_err),
        ("eval_results_match_their_tickets", eval_results_match_their_tickets),
        ("request_filter_blocks", request_filter_blocks),
        ("console_message_arrives", console_message_arrives),
        ("software_fallback_frame_is_not_blank", software_fallback_frame_is_not_blank),
        ("frame_size_follows_resize", frame_size_follows_resize),
        ("zero_size_does_not_hang", zero_size_does_not_hang),
        ("closing_page_ends_its_renderer", closing_page_ends_its_renderer),
        ("allocator_keeps_one_arena", allocator_keeps_one_arena),
    ]
}

fn main() {
    let dispatch = subprocess_dispatch();
    if let Some(code) = dispatch {
        std::process::exit(code);
    }
    let filter = std::env::args().nth(1).filter(|a| !a.starts_with('-'));
    let cache = std::env::temp_dir().join(format!("eve-cef-smoke-{}", std::process::id()));
    let cfg = CefConfig::for_tests(cache.clone());
    let e = CefEngine::start(cfg, Box::new(|_| {})).expect("CEF 시작");
    let mut h = H { e, events: vec![], evals: vec![], server: start_server(), dispatch };
    let mut failed = vec![];
    let mut ran = 0;
    for (name, f) in cases() {
        if filter.as_deref().is_some_and(|w| !name.contains(w)) {
            continue;
        }
        ran += 1;
        h.events.clear();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut h)));
        println!("test {name} ... {}", if r.is_ok() { "ok" } else { "FAILED" });
        if r.is_err() {
            failed.push(name);
        }
    }
    let H { e, .. } = h;
    e.shutdown();
    let _ = std::fs::remove_dir_all(cache);
    println!(
        "\ntest result: {}. {} passed; {} failed",
        if failed.is_empty() { "ok" } else { "FAILED" },
        ran - failed.len(),
        failed.len()
    );
    if !failed.is_empty() {
        std::process::exit(1);
    }
}
