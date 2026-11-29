//! Servo 백엔드.
//!
//! - [`run_content_process_if_requested`]: Servo가 웹 콘텐츠 프로세스를 띄울 때
//!   같은 실행 파일을 `--content-process <토큰>`으로 다시 실행하므로, `main` 맨 앞에서 불러야 한다.
//! - [`build_servo`]: 설정에 맞춰 Servo 인스턴스를 만든다.
//! - [`capture`]: 화면(창) 없이 페이지를 그려 이미지로 받는다. 테스트·CI용.
//! - [`load_then`]: 화면 없이 페이지를 연 상태에서 일을 한다. 메모리 측정용.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
pub use servo;
use servo::{
    DeviceIntRect, DeviceIntSize, EventLoopWaker, LoadStatus, Opts, Preferences, RenderingContext, RgbaImage, Servo,
    ServoBuilder, SoftwareRenderingContext, WebView, WebViewBuilder, WebViewDelegate,
};
use url::Url;

use crate::{CaptureRequest, EngineError, EngineOptions, MemoryEntry, MemoryProfile};

/// 웹 콘텐츠 프로세스로 실행된 경우 그 일을 하고 `true`를 돌려준다. 이때 호출한 쪽은 바로 끝내야 한다.
pub fn run_content_process_if_requested() -> bool {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--content-process") {
        if let Some(token) = args.next() {
            servo::run_content_process(token);
            return true;
        }
    }
    false
}

/// TLS 암호 구현을 한 번 등록한다. 여러 번 불러도 안전하다.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

pub fn build_servo(waker: Box<dyn EventLoopWaker>, options: &EngineOptions) -> Servo {
    let opts = Opts { multiprocess: options.process_model.is_multi(), ..Opts::default() };
    let mut prefs = Preferences::default();
    if options.memory == MemoryProfile::Lean {
        // 스레드마다 스택·캐시가 따로 생기므로 수를 줄이고, 메모리 HTTP 캐시 항목 수도 줄인다
        prefs.layout_threads = 1;
        prefs.thread_pool_workers_max = 2;
        prefs.thread_pool_async_runtime_workers_max = 2;
        prefs.thread_pool_webrender_workers_max = 1;
        prefs.network_http_cache_size = 500;
    }
    ServoBuilder::default().opts(opts).preferences(prefs).event_loop_waker(waker).build()
}

/// 화면 없이 돌릴 때는 우리가 직접 이벤트 루프를 돌리므로 깨우기 신호가 필요 없다.
#[derive(Clone)]
struct PollingWaker;

impl EventLoopWaker for PollingWaker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {}
}

#[derive(Default)]
struct CaptureDelegate {
    loaded: Cell<bool>,
    frame_ready: Cell<bool>,
}

impl WebViewDelegate for CaptureDelegate {
    fn notify_load_status_changed(&self, _webview: WebView, status: LoadStatus) {
        if status == LoadStatus::Complete {
            self.loaded.set(true);
        }
    }
    fn notify_new_frame_ready(&self, _webview: WebView) {
        self.frame_ready.set(true);
    }
}

/// 페이지를 화면 없이 그려 이미지로 돌려준다.
pub fn capture(request: &CaptureRequest) -> Result<RgbaImage, EngineError> {
    let image = run_headless(request, true, Duration::ZERO, |_| ())?;
    Ok(image.expect("이미지를 요청했으므로 항상 있다"))
}

/// 페이지를 화면 없이 불러온 뒤 `settle` 동안 더 돌리고, 페이지가 열려 있는 상태에서 `after`를 부른다.
/// 메모리 측정처럼 그림은 필요 없고 "페이지가 열린 상태"만 필요한 일에 쓴다.
pub fn load_then<F: FnOnce(&Servo)>(request: &CaptureRequest, settle: Duration, after: F) -> Result<(), EngineError> {
    run_headless(request, false, settle, after).map(|_| ())
}

/// Servo의 스크린샷 준비 신호가 이 시간 안에 오지 않으면, 렌더링된 화면을 직접 읽는다.
/// 멀티 프로세스에서 신호가 가끔 돌아오지 않는 경우가 있었다 (20번 중 2~3번, `docs/phase0.md`).
const SCREENSHOT_FALLBACK_AFTER: Duration = Duration::from_secs(8);

fn run_headless<F: FnOnce(&Servo)>(
    request: &CaptureRequest,
    want_image: bool,
    settle: Duration,
    after: F,
) -> Result<Option<RgbaImage>, EngineError> {
    install_crypto_provider();
    let url = Url::parse(&request.url).map_err(|e| EngineError::InvalidUrl(format!("{} ({e})", request.url)))?;

    let size = PhysicalSize::new(request.width.max(1), request.height.max(1));
    let context =
        Rc::new(SoftwareRenderingContext::new(size).map_err(|e| EngineError::RenderingContext(format!("{e:?}")))?);
    context.make_current().map_err(|e| EngineError::RenderingContext(format!("{e:?}")))?;

    let servo = build_servo(Box::new(PollingWaker), &request.options);
    let delegate = Rc::new(CaptureDelegate::default());
    let webview = WebViewBuilder::new(&servo, context.clone() as Rc<dyn RenderingContext>)
        .url(url)
        .delegate(delegate.clone())
        .build();

    let spin = |paint_always: bool| {
        servo.spin_event_loop();
        if delegate.frame_ready.replace(false) || paint_always {
            webview.paint();
        }
    };

    // 1) 페이지 불러오기
    let started = Instant::now();
    while !delegate.loaded.get() {
        if started.elapsed() > request.timeout {
            return Err(EngineError::Timeout { waited: request.timeout, stage: "페이지 불러오기" });
        }
        spin(false);
        std::thread::sleep(Duration::from_millis(4));
    }

    // 2) 그림 받기 (필요할 때만)
    let mut image = None;
    if want_image {
        let slot: Rc<RefCell<Option<Result<RgbaImage, String>>>> = Rc::default();
        let s = slot.clone();
        webview.take_screenshot(None, move |r| *s.borrow_mut() = Some(r.map_err(|e| format!("{e:?}"))));
        let asked = Instant::now();
        loop {
            spin(true);
            if let Some(r) = slot.borrow_mut().take() {
                image = Some(r.map_err(EngineError::Screenshot)?);
                break;
            }
            if asked.elapsed() > SCREENSHOT_FALLBACK_AFTER {
                let rect = DeviceIntRect::from_size(DeviceIntSize::new(size.width as i32, size.height as i32));
                if let Some(img) = context.read_to_image(rect) {
                    image = Some(img);
                    break;
                }
            }
            if started.elapsed() > request.timeout {
                return Err(EngineError::Timeout { waited: request.timeout, stage: "화면 그리기" });
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    // 3) 안정될 때까지 조금 더 돌린 뒤 호출한 쪽의 일을 한다
    let settle_until = Instant::now() + settle;
    while Instant::now() < settle_until {
        spin(false);
        std::thread::sleep(Duration::from_millis(4));
    }
    after(&servo);
    drop(webview);
    drop(servo);
    Ok(image)
}

/// 받은 메모리 보고서를 담는 칸. 보고서는 다른 스레드에서 도착한다
pub type ReportSlot = Arc<Mutex<Option<Vec<MemoryEntry>>>>;

/// Servo에 메모리 보고서를 요청한다. 모든 프로세스의 보고가 모이면 칸이 채워진다
pub fn request_memory_report(servo: &Servo) -> ReportSlot {
    use servo::profile_traits::mem::ReportKind;
    let slot: ReportSlot = Arc::default();
    let s = slot.clone();
    let callback = servo_base::generic_channel::GenericCallback::new(
        move |r: Result<servo::profile_traits::mem::MemoryReportResult, _>| {
            if let Ok(result) = r {
                let entries = result
                    .results
                    .into_iter()
                    .flat_map(|p| {
                        let (pid, main) = (p.pid, p.is_main_process);
                        p.reports.into_iter().map(move |r| MemoryEntry {
                            pid,
                            main_process: main,
                            explicit: !matches!(r.kind, ReportKind::NonExplicitSize),
                            path: r.path,
                            bytes: r.size as u64,
                        })
                    })
                    .collect();
                if let Ok(mut g) = s.lock() {
                    *g = Some(entries);
                }
            }
        },
    );
    match callback {
        Ok(cb) => servo.create_memory_report(cb),
        Err(e) => tracing::warn!("메모리 보고서 요청 실패: {e:?}"),
    }
    slot
}
