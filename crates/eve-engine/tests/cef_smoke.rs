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
use eve_engine::frames::FrameDriver;
use eve_engine::*;

const WAIT: Duration = Duration::from_secs(20);

struct H {
    e: CefEngine,
    /// 앱처럼 화면 박자를 넣는다 (외부 화면 박자). 끄면 CEF는 화면을 만들지 않는다
    drive: bool,
    frames: FrameDriver,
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
            let now = Instant::now();
            if self.drive && self.frames.due(now) {
                for p in self.e.pages() {
                    self.e.begin_frame(p);
                }
            }
            let new = self.e.drain_events();
            if !new.is_empty() {
                self.frames.activity(now);
            }
            self.events.extend(new);
            self.evals.extend(self.e.drain_evals());
            if done(self) {
                return;
            }
            if start.elapsed() >= WAIT {
                let tail: Vec<_> = self.events.iter().rev().take(12).rev().collect();
                panic!("{what}: {}초 안에 일어나지 않음. 최근 이벤트: {tail:?}", WAIT.as_secs());
            }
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

/// 링크 시험 페이지: 위 왼쪽은 새 탭 링크, 그 아래는 마우스만 올리는 링크, 오른쪽 위는 로그인 창처럼 `window.open`을 여는 단추.
/// 자식이 보낸 메시지를 제목으로
const LINKS_HTML: &str = "<!doctype html><title>links</title><style>a,button{position:absolute;width:200px;height:100px;display:block}</style>\
<a id=blank href=/child.html target=_blank style=left:0;top:0>open</a><a id=hover href=/target.html style=left:0;top:200px>hover</a>\
<button id=login style=left:400px;top:0 onclick=\"window.open('/child.html','login','width=400,height=500')\">login</button>\
<script>addEventListener('message',e=>document.title='got:'+e.data)</script>";
/// 사용자 동작 없이 스스로 팝업을 여는 페이지
const AUTO_POPUP_HTML: &str = "<!doctype html><title>auto</title><script>\
setTimeout(()=>{document.title=window.open('/child.html')?'opened':'blocked'},200)</script>";
const DOWNLOAD_HTML: &str = "<!doctype html><title>dl</title><a href=/dl.bin style=position:absolute;left:0;top:0;width:200px;height:100px;display:block>dl</a>";
const DOWNLOAD_BODY: &str = "eve download";

/// 시험용 HTTP 서버: /img.html, /ok.png, /blocked.png, /links.html, /child.html, /dl.html, /dl.bin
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
            let mut extra = "";
            if path == "/slow.bin" {
                // 느린 다운로드: 1MB라고 알리고 64KB씩 0.2초마다 보낸다 (일시정지·취소 시험). 다른 요청을 막지 않게 따로
                std::thread::spawn(move || {
                    let head = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"slow.bin\"\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\n";
                    if s.write_all(head.as_bytes()).is_err() {
                        return;
                    }
                    for _ in 0..16 {
                        if s.write_all(&[7u8; 65536]).is_err() {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                });
                continue;
            }
            let (ctype, body): (&str, Vec<u8>) = if path.ends_with(".png") {
                ("image/png", png.to_vec())
            } else if path == "/icon.html" {
                (
                    "text/html; charset=utf-8",
                    b"<!doctype html><title>icon</title><link rel=icon href=fav.png><p>x".to_vec(),
                )
            } else if path == "/links.html" {
                ("text/html; charset=utf-8", LINKS_HTML.as_bytes().to_vec())
            } else if path == "/auto.html" {
                ("text/html; charset=utf-8", AUTO_POPUP_HTML.as_bytes().to_vec())
            } else if path == "/child.html" {
                ("text/html; charset=utf-8", b"<!doctype html><title>child</title><p>child".to_vec())
            } else if path == "/dl.html" {
                ("text/html; charset=utf-8", DOWNLOAD_HTML.as_bytes().to_vec())
            } else if path == "/dl.bin" {
                extra = "Content-Disposition: attachment; filename=\"eve-dl.txt\"\r\n";
                ("application/octet-stream", DOWNLOAD_BODY.as_bytes().to_vec())
            } else {
                (
                    "text/html; charset=utf-8",
                    b"<!doctype html><title>img</title><img id=a src=ok.png><img id=b src=blocked.png>".to_vec(),
                )
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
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
        if let Some(Frame::Cpu { bgra, width, height }) = h.e.take_frame(p) {
            got = Some((eve_engine::bgra_to_rgba(&bgra), width, height));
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

// --- 계획 2 Task 2: 불러오기 단계·상태 글·새 페이지·팝업·다운로드 ---

fn click(h: &mut H, p: PageId, x: f32, y: f32) {
    let m = Mods::default();
    h.e.send_input(p, InputEvent::MouseMove { x, y, mods: m });
    for down in [true, false] {
        h.e.send_input(p, InputEvent::MouseButton { x, y, button: MouseButton::Left, down, clicks: 1, mods: m });
    }
}

/// 페이지가 그려지고 입력을 받을 준비가 될 때까지 (두 번의 requestAnimationFrame).
/// 불러오기가 끝난 직후, 첫 화면을 내기 전에 보낸 마우스 입력은 크롬이 맞힐 곳을 아직 몰라 버린다 (사람은 화면을 보고 움직이므로 늘 그 뒤다)
fn settle(h: &mut H, p: PageId) {
    let r = h.eval_wait(p, "new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(1))))");
    assert_eq!(r, Ok(serde_json::json!(1)));
}

fn finished(h: &H, p: PageId) -> bool {
    h.events.iter().any(|(id, ev)| *id == p && matches!(ev, PageEvent::LoadFinished { .. }))
}

fn load_events_bracket_the_load(h: &mut H) {
    let url = format!("file://{}", pages_dir().join("hello.html").canonicalize().unwrap().display());
    let p = h.e.create_page(&url, (800, 600), 1.0);
    h.pump_until("LoadFinished", |h| finished(h, p));
    let mine: Vec<&PageEvent> = h.events.iter().filter(|(id, _)| *id == p).map(|(_, e)| e).collect();
    let started: Vec<usize> =
        mine.iter().enumerate().filter(|(_, e)| matches!(e, PageEvent::LoadStarted)).map(|(i, _)| i).collect();
    let done: Vec<usize> =
        mine.iter().enumerate().filter(|(_, e)| matches!(e, PageEvent::LoadFinished { .. })).map(|(i, _)| i).collect();
    assert_eq!((started.len(), done.len()), (1, 1), "{mine:?}");
    assert!(started[0] < done[0], "{mine:?}");
    h.e.close_page(p);
}

fn status_text_follows_hovered_link(h: &mut H) {
    let p = h.open_loaded(&format!("{}/links.html", h.server));
    settle(h, p);
    h.e.send_input(p, InputEvent::MouseMove { x: 50.0, y: 250.0, mods: Mods::default() });
    h.pump_until("status shows link", |h| {
        h.events
            .iter()
            .any(|(id, ev)| *id == p && matches!(ev, PageEvent::StatusText(Some(t)) if t.ends_with("/target.html")))
    });
    h.events.clear();
    h.e.send_input(p, InputEvent::MouseMove { x: 500.0, y: 500.0, mods: Mods::default() });
    h.pump_until("status cleared", |h| h.events.iter().any(|(id, ev)| *id == p && *ev == PageEvent::StatusText(None)));
    h.e.close_page(p);
}

/// links.html의 (x, y)를 눌러 새 페이지를 연다 → (여는 페이지, 새 페이지)
fn open_child(h: &mut H, x: f32, y: f32, want: OpenKind) -> (PageId, PageId) {
    let p = h.open_loaded(&format!("{}/links.html", h.server));
    settle(h, p);
    click(h, p, x, y);
    let mut child = None;
    h.pump_until("NewPage", |h| {
        child = h.events.iter().find_map(|(id, ev)| match ev {
            PageEvent::NewPage { page, url, kind } if *id == p => {
                assert!(url.ends_with("/child.html"), "{url}");
                assert_eq!(*kind, want);
                Some(*page)
            }
            _ => None,
        });
        child.is_some()
    });
    let c = child.unwrap();
    h.pump_until("child loaded", |h| finished(h, c));
    (p, c)
}

fn link_with_target_blank_creates_new_page(h: &mut H) {
    let (p, c) = open_child(h, 50.0, 50.0, OpenKind::ForegroundTab);
    assert_ne!(p, c);
    // target=_blank 링크는 크롬처럼 noopener (여는 페이지에 접근하지 못한다)
    assert_eq!(h.eval_wait(c, "window.opener === null"), Ok(serde_json::json!(true)));
    h.e.close_page(c);
    h.e.close_page(p);
}

/// 로그인 창(구글·카카오·네이버 등)은 단추를 눌러 `window.open`으로 열고, 결과를 `window.opener`로 돌려준다
fn new_page_keeps_opener(h: &mut H) {
    let (p, c) = open_child(h, 500.0, 50.0, OpenKind::Popup);
    assert_eq!(h.eval_wait(c, "window.opener !== null"), Ok(serde_json::json!(true)));
    assert_eq!(h.eval_wait(c, "window.opener.postMessage('hi', '*'); 1"), Ok(serde_json::json!(1)));
    h.pump_until("opener got message", |h| {
        h.events.iter().any(|(id, ev)| *id == p && *ev == PageEvent::TitleChanged("got:hi".into()))
    });
    h.e.close_page(c);
    h.e.close_page(p);
}

fn popup_without_gesture_is_blocked(h: &mut H) {
    // 스크립트 실행(eval)은 AI 조작을 위해 사용자 동작으로 치므로, 페이지가 스스로 여는 경우로 시험한다.
    // 크롬의 팝업 차단기가 CEF보다 먼저 막아 `PopupBlocked`는 오지 않을 수 있다: 막혔다는 것은 페이지가 본 결과로 확인한다
    let p = h.e.create_page(&format!("{}/auto.html", h.server), (800, 600), 1.0);
    h.pump_until("window.open returned null", |h| {
        h.events.iter().any(|(id, ev)| *id == p && *ev == PageEvent::TitleChanged("blocked".into()))
    });
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(500) {
        h.e.pump();
        h.events.extend(h.e.drain_events());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!h.events.iter().any(|(_, ev)| matches!(ev, PageEvent::NewPage { .. })), "{:?}", h.events);
    h.e.close_page(p);
}

fn request_info_names_its_page(h: &mut H) {
    let seen = Arc::new(std::sync::Mutex::new(Vec::<PageId>::new()));
    let s2 = seen.clone();
    h.e.set_request_filter(Arc::new(move |r: &RequestInfo| {
        s2.lock().unwrap().push(r.page);
        RequestVerdict::Allow
    }));
    let p = h.open_loaded(&format!("{}/img.html", h.server));
    h.e.set_request_filter(Arc::new(|_: &RequestInfo| RequestVerdict::Allow));
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty() && seen.iter().all(|x| *x == p), "{seen:?} vs {p:?}");
    h.e.close_page(p);
}

fn download_link_saves_to_download_dir(h: &mut H) {
    let mut names = vec![];
    for _ in 0..2 {
        let p = h.open_loaded(&format!("{}/dl.html", h.server));
        settle(h, p);
        click(h, p, 50.0, 50.0);
        let path = wait_download_done(h);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), DOWNLOAD_BODY);
        let url = h.events.iter().find_map(|(_, ev)| match ev {
            PageEvent::Download { url, .. } => Some(url.clone()),
            _ => None,
        });
        assert!(url.as_deref().is_some_and(|u| u.ends_with("/dl.bin")), "{url:?}");
        names.push(path.file_name().unwrap().to_string_lossy().to_string());
        h.events.clear();
        h.e.close_page(p);
    }
    assert_eq!(names, ["eve-dl.txt", "eve-dl (1).txt"]);
}

/// 다운로드가 끝날 때까지 펌프하고 저장된 경로를 돌려준다
fn wait_download_done(h: &mut H) -> std::path::PathBuf {
    let mut path = None;
    h.pump_until("download done", |h| {
        path = h.events.iter().find_map(|(_, ev)| match ev {
            PageEvent::Download { state: DownloadState::Done(path), .. } => Some(path.clone()),
            _ => None,
        });
        path.is_some()
    });
    path.unwrap()
}

/// 다시 받기: 받은 주소를 페이지에서 다시 내려받는다 (계획 4 Task 1)
fn download_can_be_retried_from_page(h: &mut H) {
    let p = h.open_loaded(&format!("{}/dl.html", h.server));
    settle(h, p);
    h.events.clear();
    h.e.start_download(p, &format!("{}/dl.bin", h.server));
    let first = wait_download_done(h);
    h.events.clear();
    h.e.start_download(p, &format!("{}/dl.bin", h.server));
    let second = wait_download_done(h);
    assert_ne!(first, second);
    assert_eq!(std::fs::read_to_string(&second).unwrap(), DOWNLOAD_BODY);
    h.events.clear();
    h.e.close_page(p);
}

/// 받는 중인 다운로드를 일시정지했다가 계속하고, 다른 것은 취소한다. 탭을 닫아도 조작된다 (계획 4 Task 1)
fn download_can_be_paused_resumed_and_canceled(h: &mut H) {
    let p = h.open_loaded(&format!("{}/dl.html", h.server));
    settle(h, p);
    h.events.clear();
    h.e.start_download(p, &format!("{}/slow.bin", h.server));
    let id = wait_download_state(h, |s| *s == DownloadState::InProgress);
    h.e.download_action(id, DownloadAction::Pause);
    wait_download_state(h, |s| *s == DownloadState::Paused);
    h.e.download_action(id, DownloadAction::Resume);
    wait_download_state(h, |s| *s == DownloadState::InProgress);
    h.e.download_action(id, DownloadAction::Cancel);
    wait_download_state(h, |s| *s == DownloadState::Canceled);
    // 끝난 번호에 또 보내도 아무 일 없다
    h.e.download_action(id, DownloadAction::Resume);
    h.events.clear();
    // 받는 중에 탭을 닫아도 다운로드는 계속되고 조작된다. 앱에는 다운로드 소식만 오고, 끝나면 페이지가 정말 닫힌다
    h.e.start_download(p, &format!("{}/slow.bin", h.server));
    let id = wait_download_state(h, |s| *s == DownloadState::InProgress);
    h.e.close_page(p);
    h.e.download_action(id, DownloadAction::Pause);
    wait_download_state(h, |s| *s == DownloadState::Paused);
    h.e.download_action(id, DownloadAction::Resume);
    let path = wait_download_done(h);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 1_048_576);
    // 앞 시험의 다른 페이지가 보낸 화면 소식은 섞일 수 있다 (Windows에서 확인). 닫은 페이지 p에서는 다운로드 소식만
    assert!(h.events.iter().all(|(q, ev)| *q != p || matches!(ev, PageEvent::Download { .. })), "{:?}", h.events);
    h.events.clear();
}

/// 이 상태의 다운로드 이벤트가 올 때까지 펌프하고 다운로드 번호를 돌려준다 (본 이벤트는 지운다)
fn wait_download_state(h: &mut H, want: impl Fn(&DownloadState) -> bool) -> u32 {
    let mut found = None;
    h.pump_until("download state", |h| {
        found = h.events.iter().find_map(|(_, ev)| match ev {
            PageEvent::Download { id, state, .. } if want(state) => Some(*id),
            _ => None,
        });
        found.is_some()
    });
    h.events.clear();
    found.unwrap()
}

// --- 계획 2 Task 3: 다크·외부 화면 박자 ---

fn set_dark_changes_prefers_color_scheme(h: &mut H) {
    let p = h.open_loaded("data:text/html,<p>x");
    let q = "matchMedia('(prefers-color-scheme: dark)').matches";
    h.e.set_dark(p, true);
    assert_eq!(h.eval_wait(p, q), Ok(serde_json::json!(true)));
    h.e.set_dark(p, false);
    assert_eq!(h.eval_wait(p, q), Ok(serde_json::json!(false)));
    h.e.close_page(p);
}

/// 사이트 아이콘: 페이지가 알린 아이콘을 받아 RGBA로 알린다 (탭에 그린다)
fn favicon_arrives_as_rgba(h: &mut H) {
    let p = h.open_loaded(&format!("{}/icon.html", h.server));
    let mut got = None;
    h.pump_until("favicon", |h| {
        got = h.events.iter().find_map(|(id, ev)| match ev {
            PageEvent::Favicon { rgba, width, height } if *id == p => Some((rgba.len(), *width, *height)),
            _ => None,
        });
        got.is_some()
    });
    let (len, w, hh) = got.unwrap();
    assert!(w >= 1 && hh >= 1);
    assert_eq!(len, (w * hh * 4) as usize);
    h.e.close_page(p);
}

/// 크롬처럼: 다크를 켜면 다크 테마가 없는 흰 페이지도 엔진이 어둡게 그린다 (자동 다크 모드)
fn set_dark_darkens_light_pages_like_chrome(h: &mut H) {
    let p = h.open_loaded("data:text/html,<body style='margin:0;background:white'><p>x</p></body>");
    let mean = |rgba: &[u8]| {
        rgba.chunks(4).map(|px| px[0] as u64 + px[1] as u64 + px[2] as u64).sum::<u64>() / (rgba.len() as u64 / 4) / 3
    };
    h.e.set_dark(p, true);
    let t = Instant::now();
    h.pump_until("dark", |_| t.elapsed() > Duration::from_millis(500));
    h.e.resize(p, (800, 600), 1.0);
    let (rgba, _, _) = next_cpu_frame(h, p);
    assert!(mean(&rgba) < 80, "다크에서 흰 페이지 평균 밝기 {}", mean(&rgba));
    h.e.set_dark(p, false);
    let t = Instant::now();
    h.pump_until("dark", |_| t.elapsed() > Duration::from_millis(500));
    h.e.invalidate(p);
    let (rgba, _, _) = next_cpu_frame(h, p);
    assert!(mean(&rgba) > 200, "다크를 끄면 다시 밝게 {}", mean(&rgba));
    h.e.close_page(p);
}

fn frames_in(h: &mut H, p: PageId, d: Duration) -> usize {
    h.events.clear();
    let start = Instant::now();
    while start.elapsed() < d {
        h.pump_until("pump", |_| true);
        std::thread::sleep(Duration::from_millis(5));
    }
    h.events.iter().filter(|(id, ev)| *id == p && *ev == PageEvent::FrameReady).count()
}

fn external_begin_frame_drives_frames(h: &mut H) {
    // 계속 움직이는 페이지: 화면 박자가 있을 때만 새 화면이 나온다
    let page = "data:text/html,<body><div id=d style=width:100px;height:100px;background:red></div>\
<script>let n=0;(function f(){d.style.marginLeft=((n++)&127)+'px';requestAnimationFrame(f)})()</script>";
    // (data 주소 안에서 %는 퍼센트 인코딩으로 읽히므로 쓰지 않는다)
    let p = h.open_loaded(page);
    h.drive = false;
    let _ = frames_in(h, p, Duration::from_millis(300)); // 이미 나온 화면은 버린다
    let without = frames_in(h, p, Duration::from_secs(1));
    h.drive = true;
    let with = frames_in(h, p, Duration::from_secs(1));
    assert!(without <= 1, "박자 없이 화면 {without}장");
    assert!(with >= 20, "60Hz 박자로 1초에 화면 {with}장");
    h.e.close_page(p);
}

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
        ("load_events_bracket_the_load", load_events_bracket_the_load),
        ("status_text_follows_hovered_link", status_text_follows_hovered_link),
        ("link_with_target_blank_creates_new_page", link_with_target_blank_creates_new_page),
        ("new_page_keeps_opener", new_page_keeps_opener),
        ("popup_without_gesture_is_blocked", popup_without_gesture_is_blocked),
        ("request_info_names_its_page", request_info_names_its_page),
        ("download_link_saves_to_download_dir", download_link_saves_to_download_dir),
        ("download_can_be_retried_from_page", download_can_be_retried_from_page),
        ("download_can_be_paused_resumed_and_canceled", download_can_be_paused_resumed_and_canceled),
        ("set_dark_changes_prefers_color_scheme", set_dark_changes_prefers_color_scheme),
        ("set_dark_darkens_light_pages_like_chrome", set_dark_darkens_light_pages_like_chrome),
        ("favicon_arrives_as_rgba", favicon_arrives_as_rgba),
        ("external_begin_frame_drives_frames", external_begin_frame_drives_frames),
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
    let mut h = H {
        e,
        drive: true,
        frames: FrameDriver::new(60.0),
        events: vec![],
        evals: vec![],
        server: start_server(),
        dispatch,
    };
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
