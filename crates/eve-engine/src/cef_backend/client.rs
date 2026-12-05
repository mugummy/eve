//! CEF 핸들러들: CEF가 알려 주는 일을 [`PageEvent`]로 바꿔 쌓는다.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use cef::*;

use super::Waker;
use crate::api::{self, *};

/// 핸들러들과 엔진이 함께 쓰는 상태
#[derive(Default)]
pub(crate) struct Shared {
    pub events: Vec<(PageId, PageEvent)>,
    /// 끄는 중인 끌어 놓기 (페이지마다 하나)
    pub drags: HashMap<PageId, super::dnd::ActiveDrag>,
    pub evals: Vec<(EvalTicket, Result<serde_json::Value, String>)>,
    /// DevTools 메시지 번호 → 스크립트 요청
    pub pending: HashMap<i32, EvalTicket>,
    pub frames: HashMap<PageId, api::Frame>,
    /// 페이지 크기(CSS 픽셀)와 배율
    pub sizes: HashMap<PageId, ((u32, u32), f32)>,
    /// 아직 닫히지 않은 페이지
    pub live: HashSet<PageId>,
    /// 화면 통계
    pub stats: HashMap<PageId, super::render::FrameStats>,
    /// GPU 공유 텍스처를 가져올 장치 (`CefEngine::set_gpu`)
    pub gpu: Option<(wgpu::Device, wgpu::Queue)>,
    /// GPU 가져오기가 계속 실패하면 새 페이지부터 CPU 화면으로
    pub force_software: bool,
    /// 마지막으로 쓴 페이지 번호 (앱이 연 페이지와 팝업이 같이 쓴다)
    pub next_page: u64,
    /// 설정에서 GPU 화면을 켰는가 (`CefConfig::gpu`)
    pub cfg_gpu: bool,
    pub frame_rate: u32,
    /// 외부 화면 박자 (`CefConfig::external_begin_frame`)
    pub external_begin_frame: bool,
    pub download_dir: PathBuf,
    /// 만드는 중인 팝업 → (여는 페이지, 주소, 여는 방식)
    pub popups: HashMap<PageId, (PageId, String, OpenKind)>,
    /// CEF가 만든 팝업 브라우저: 엔진이 `pump`에서 받아 페이지로 등록한다
    pub adopted: Vec<(PageId, cef::Browser)>,
    /// 받는 중인 다운로드가 쓸 경로 (같은 이름이 겹치지 않게)
    pub reserved: HashSet<PathBuf>,
    /// 받는 중인 다운로드의 조작 콜백 (다운로드 번호별, 끝나면 지운다). 페이지를 닫아도 남는다
    pub download_callbacks: HashMap<u32, DownloadItemCallback>,
    /// 받는 중인 다운로드 → 그것을 시작한 페이지 (그 페이지를 닫을 때 다운로드가 끝날 때까지 남겨 둔다)
    pub download_pages: HashMap<u32, PageId>,
}

impl Shared {
    /// 새 페이지를 GPU 공유 텍스처로 받을지 (설정이 켜져 있고, 장치가 있고, 계속 실패하지 않았을 때)
    pub fn gpu_ready(&self) -> bool {
        self.cfg_gpu && self.gpu.is_some() && !self.force_software
    }

    pub fn alloc_page(&mut self) -> PageId {
        self.next_page += 1;
        PageId(self.next_page)
    }
}

/// 커서 핸들 타입은 OS마다 다르다 (Linux 숫자, Windows HCURSOR, macOS 포인터)
#[cfg(target_os = "macos")]
type CursorArg = *mut u8;
#[cfg(not(target_os = "macos"))]
type CursorArg = cef::CursorHandle;

fn text(s: Option<&CefString>) -> String {
    s.map(|s| s.to_string()).unwrap_or_default()
}

// --- App: 명령줄 스위치와 메시지 펌프 ---

/// 쉼표 목록 두 개를 합친다 (순서 유지, 중복 없음)
pub(crate) fn merge_list(existing: &str, ours: &str) -> String {
    let mut out: Vec<&str> = vec![];
    for f in existing.split(',').chain(ours.split(',')).map(str::trim).filter(|f| !f.is_empty()) {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out.join(",")
}

/// 값이 쉼표 목록인 스위치: 이미 있으면 바꾸지 않고 합친다
const LIST_SWITCHES: &[&str] =
    &["disable-features", "enable-features", "disable-blink-features", "enable-blink-features"];

wrap_browser_process_handler! {
    struct PumpHandler {
        waker: Arc<Mutex<Option<Waker>>>,
    }

    impl BrowserProcessHandler {
        fn on_schedule_message_pump_work(&self, delay_ms: i64) {
            if let Some(w) = self.waker.lock().unwrap().as_ref() {
                w(Duration::from_millis(delay_ms.max(0) as u64));
            }
        }
    }
}

wrap_app! {
    struct EveApp {
        waker: Arc<Mutex<Option<Waker>>>,
        switches: Vec<String>,
    }

    impl App {
        fn on_before_command_line_processing(&self, _process_type: Option<&CefString>, command_line: Option<&mut CommandLine>) {
            let Some(cmd) = command_line else { return };
            for s in &self.switches {
                match s.split_once('=') {
                    Some((k, v)) if LIST_SWITCHES.contains(&k) => {
                        let name = CefString::from(k);
                        let existing = CefString::from(&cmd.switch_value(Some(&name))).to_string();
                        cmd.append_switch_with_value(Some(&name), Some(&CefString::from(merge_list(&existing, v).as_str())));
                    }
                    Some((k, v)) => cmd.append_switch_with_value(Some(&CefString::from(k)), Some(&CefString::from(v))),
                    None => cmd.append_switch(Some(&CefString::from(s.as_str()))),
                }
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(PumpHandler::new(self.waker.clone()))
        }
    }
}

pub(crate) fn app(waker: Arc<Mutex<Option<Waker>>>, switches: Vec<String>) -> cef::App {
    EveApp::new(waker, switches)
}

// --- 주소·제목·콘솔·커서 ---

fn cursor_kind(t: CursorType) -> CursorKind {
    match t {
        CursorType::HAND => CursorKind::Pointer,
        CursorType::IBEAM | CursorType::VERTICALTEXT => CursorKind::Text,
        CursorType::WAIT | CursorType::PROGRESS => CursorKind::Wait,
        CursorType::MOVE => CursorKind::Move,
        CursorType::EASTRESIZE | CursorType::WESTRESIZE | CursorType::EASTWESTRESIZE | CursorType::COLUMNRESIZE => {
            CursorKind::ResizeEw
        }
        CursorType::NORTHRESIZE | CursorType::SOUTHRESIZE | CursorType::NORTHSOUTHRESIZE | CursorType::ROWRESIZE => {
            CursorKind::ResizeNs
        }
        CursorType::NOTALLOWED | CursorType::NODROP => CursorKind::NotAllowed,
        CursorType::GRAB => CursorKind::Grab,
        CursorType::GRABBING => CursorKind::Grabbing,
        CursorType::CROSS => CursorKind::Crosshair,
        CursorType::HELP => CursorKind::Help,
        _ => CursorKind::Default,
    }
}

fn console_level(l: LogSeverity) -> ConsoleLevel {
    match l {
        LogSeverity::WARNING => ConsoleLevel::Warn,
        LogSeverity::ERROR | LogSeverity::FATAL => ConsoleLevel::Error,
        LogSeverity::VERBOSE => ConsoleLevel::Debug,
        _ => ConsoleLevel::Info,
    }
}

wrap_display_handler! {
    struct Display {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
    }

    impl DisplayHandler {
        fn on_address_change(&self, _browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>, url: Option<&CefString>) {
            if frame.is_some_and(|f| f.is_main() == 1) {
                self.shared.lock().unwrap().events.push((self.page, PageEvent::UrlChanged(text(url))));
            }
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            self.shared.lock().unwrap().events.push((self.page, PageEvent::TitleChanged(text(title))));
        }

        /// 페이지가 알린 사이트 아이콘의 첫 주소를 받아 온다 (탭 크기에 맞게 최대 32px)
        fn on_favicon_urlchange(&self, browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            let Some(first) = icon_urls.and_then(first_string) else { return };
            let Some(host) = browser.and_then(|b| b.host()) else { return };
            let mut done = FaviconDone::new(self.page, self.shared.clone());
            host.download_image(Some(&CefString::from(first.as_str())), 1, 32, 0, Some(&mut done));
        }

        fn on_console_message(
            &self,
            _browser: Option<&mut Browser>,
            level: LogSeverity,
            message: Option<&CefString>,
            _source: Option<&CefString>,
            _line: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            let ev = PageEvent::Console { level: console_level(level), text: text(message) };
            self.shared.lock().unwrap().events.push((self.page, ev));
            0
        }

        fn on_status_message(&self, _browser: Option<&mut Browser>, value: Option<&CefString>) {
            let t = text(value);
            let ev = PageEvent::StatusText(if t.is_empty() { None } else { Some(t) });
            self.shared.lock().unwrap().events.push((self.page, ev));
        }

        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: CursorArg,
            type_: CursorType,
            _custom_cursor_info: Option<&CursorInfo>,
        ) -> ::std::os::raw::c_int {
            self.shared.lock().unwrap().events.push((self.page, PageEvent::Cursor(cursor_kind(type_))));
            1
        }

        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, fullscreen: ::std::os::raw::c_int) {
            self.shared.lock().unwrap().events.push((self.page, PageEvent::Fullscreen(fullscreen == 1)));
        }
    }
}

// --- 로드 상태 ---

wrap_load_handler! {
    struct Load {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: ::std::os::raw::c_int,
            can_go_back: ::std::os::raw::c_int,
            can_go_forward: ::std::os::raw::c_int,
        ) {
            let ev = PageEvent::LoadState { loading: is_loading == 1, can_back: can_go_back == 1, can_forward: can_go_forward == 1 };
            self.shared.lock().unwrap().events.push((self.page, ev));
        }

        fn on_load_start(&self, _browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>, _transition_type: TransitionType) {
            if frame.is_some_and(|f| f.is_main() == 1) {
                self.shared.lock().unwrap().events.push((self.page, PageEvent::LoadStarted));
            }
        }

        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>, http_status_code: ::std::os::raw::c_int) {
            if frame.is_some_and(|f| f.is_main() == 1) {
                self.shared.lock().unwrap().events.push((self.page, PageEvent::LoadFinished { status: http_status_code }));
            }
        }
    }
}

// --- 팝업·닫힘 ---

pub(crate) fn open_kind(d: WindowOpenDisposition) -> OpenKind {
    if d == WindowOpenDisposition::NEW_BACKGROUND_TAB {
        OpenKind::BackgroundTab
    } else if d == WindowOpenDisposition::NEW_WINDOW {
        OpenKind::Window
    } else if d == WindowOpenDisposition::NEW_POPUP {
        OpenKind::Popup
    } else {
        OpenKind::ForegroundTab
    }
}

wrap_life_span_handler! {
    struct Life {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
        filter: Arc<RwLock<Option<RequestFilter>>>,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut cef::Frame>,
            _popup_id: ::std::os::raw::c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: ::std::os::raw::c_int,
            _popup_features: Option<&PopupFeatures>,
            window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            let url = text(target_url);
            let mut s = self.shared.lock().unwrap();
            // 사용자 동작 없는 팝업은 막는다 (크롬의 팝업 차단과 같게)
            if user_gesture != 1 {
                s.events.push((self.page, PageEvent::PopupBlocked { url }));
                return 1;
            }
            // 막고 주소만 새 탭으로 열면 window.opener가 끊겨 로그인 창이 끝나지 않는다.
            // 그래서 CEF가 화면 없는 브라우저로 만들게 하고, 만들어지면(on_after_created) 앱에 알린다
            let (Some(window_info), Some(client)) = (window_info, client) else {
                s.events.push((self.page, PageEvent::PopupBlocked { url }));
                return 1;
            };
            let id = s.alloc_page();
            let size = s.sizes.get(&self.page).copied().unwrap_or(((800, 600), 1.0));
            s.sizes.insert(id, size);
            s.live.insert(id);
            s.popups.insert(id, (self.page, url, open_kind(target_disposition)));
            window_info.windowless_rendering_enabled = 1;
            window_info.shared_texture_enabled = s.gpu_ready() as _;
            window_info.external_begin_frame_enabled = s.external_begin_frame as _;
            if let Some(settings) = settings {
                settings.windowless_frame_rate = s.frame_rate as _;
                settings.background_color = 0xFFFF_FFFF;
            }
            drop(s);
            *client = Some(self::client(id, self.shared.clone(), self.filter.clone()));
            0
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            let mut s = self.shared.lock().unwrap();
            if let Some((opener, url, kind)) = s.popups.remove(&self.page) {
                s.adopted.push((self.page, browser.clone()));
                s.events.push((opener, PageEvent::NewPage { page: self.page, url, kind }));
            }
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            let mut s = self.shared.lock().unwrap();
            s.live.remove(&self.page);
            s.sizes.remove(&self.page);
            s.frames.remove(&self.page);
            s.stats.remove(&self.page);
            s.popups.remove(&self.page);
            s.events.push((self.page, PageEvent::Closed));
        }
    }
}

// --- 리소스 요청 (광고 차단). 네트워크 스레드에서 불린다 ---

fn resource_kind(t: ResourceType) -> ResourceKind {
    match t {
        ResourceType::MAIN_FRAME => ResourceKind::Document,
        ResourceType::SUB_FRAME => ResourceKind::Frame,
        ResourceType::SCRIPT | ResourceType::WORKER | ResourceType::SHARED_WORKER | ResourceType::SERVICE_WORKER => {
            ResourceKind::Script
        }
        ResourceType::IMAGE | ResourceType::FAVICON => ResourceKind::Image,
        ResourceType::STYLESHEET => ResourceKind::Stylesheet,
        ResourceType::MEDIA => ResourceKind::Media,
        ResourceType::XHR => ResourceKind::Xhr,
        ResourceType::FONT_RESOURCE => ResourceKind::Font,
        _ => ResourceKind::Other,
    }
}

wrap_resource_request_handler! {
    struct Resources {
        page: PageId,
        filter: Arc<RwLock<Option<RequestFilter>>>,
    }

    impl ResourceRequestHandler {
        fn on_before_resource_load(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut cef::Frame>,
            request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            let (Some(req), Some(filter)) = (request, self.filter.read().unwrap().clone()) else {
                return ReturnValue::CONTINUE;
            };
            let top_url = browser
                .and_then(|b| b.main_frame())
                .map(|f| CefString::from(&f.url()).to_string())
                .unwrap_or_default();
            let info = RequestInfo {
                page: self.page,
                url: CefString::from(&req.url()).to_string(),
                top_url,
                kind: resource_kind(req.resource_type()),
            };
            match filter(&info) {
                RequestVerdict::Block => ReturnValue::CANCEL,
                RequestVerdict::Allow => ReturnValue::CONTINUE,
            }
        }
    }
}

wrap_request_handler! {
    struct Requests {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
        filter: Arc<RwLock<Option<RequestFilter>>>,
    }

    impl RequestHandler {
        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut cef::Frame>,
            _request: Option<&mut Request>,
            _is_navigation: ::std::os::raw::c_int,
            _is_download: ::std::os::raw::c_int,
            _request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut ::std::os::raw::c_int>,
        ) -> Option<ResourceRequestHandler> {
            Some(Resources::new(self.page, self.filter.clone()))
        }

        fn on_render_process_terminated(
            &self,
            _browser: Option<&mut Browser>,
            _status: TerminationStatus,
            _error_code: ::std::os::raw::c_int,
            _error_string: Option<&CefString>,
        ) {
            self.shared.lock().unwrap().events.push((self.page, PageEvent::Crashed));
        }
    }
}

// --- 다운로드: 묻지 않고 다운로드 폴더에 (이어받기·관리 화면은 설계 5의 다운로드 단계) ---

/// 다운로드 폴더 안에서 겹치지 않는 경로: 이미 있거나 받는 중이면 `이름 (1).확장자`, `(2)`, …
/// 이름에 들어 있는 폴더 부분은 버린다 (사이트가 `../`로 다른 곳에 쓰지 못하게)
pub(crate) fn unique_path(dir: &Path, suggested: &str, taken: &HashSet<PathBuf>) -> PathBuf {
    let name = Path::new(suggested)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.trim().is_empty() && n != "." && n != "..")
        .unwrap_or_else(|| "download".into());
    let free = |p: &PathBuf| !p.exists() && !taken.contains(p);
    let first = dir.join(&name);
    if free(&first) {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name.as_str(), ""),
    };
    (1..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(free).expect("끝없는 번호 중 빈 것이 있다")
}

wrap_download_image_callback! {
    struct FaviconDone {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(&self, _url: Option<&CefString>, _status: ::std::os::raw::c_int, image: Option<&mut Image>) {
            let Some(image) = image else { return };
            // 화면 배율 1·2 중 있는 것 (아이콘 파일에 든 크기에 따라)
            let bitmap = [1.0f32, 2.0].into_iter().find_map(|scale| {
                let (mut w, mut h) = (0, 0);
                let bin = image.as_bitmap(scale, ColorType::RGBA_8888, AlphaType::POSTMULTIPLIED, Some(&mut w), Some(&mut h))?;
                let mut rgba = vec![0u8; bin.size()];
                bin.data(Some(&mut rgba), 0);
                (w > 0 && h > 0 && rgba.len() == (w * h * 4) as usize).then_some((rgba, w as u32, h as u32))
            });
            if let Some((rgba, width, height)) = bitmap {
                self.shared.lock().unwrap().events.push((self.page, PageEvent::Favicon { rgba, width, height }));
            }
        }
    }
}

/// 문자열 목록의 첫 값 (CEF가 빌려 준 목록이라 직접 읽는다)
fn first_string(list: &mut CefStringList) -> Option<String> {
    let raw: *mut sys::_cef_string_list_t = list.into();
    // SAFETY: CEF가 이 콜백 동안 빌려 준 목록. 크기와 첫 값만 읽고 소유하지 않는다
    unsafe {
        if raw.is_null() || sys::cef_string_list_size(raw) == 0 {
            return None;
        }
        let mut value = std::mem::zeroed();
        if sys::cef_string_list_value(raw, 0, &mut value) == 0 {
            return None;
        }
        let s = CefString::from(std::ptr::from_ref(&value)).to_string();
        // 목록이 복사해 준 값은 우리가 지운다
        sys::cef_string_utf16_clear(&mut value);
        Some(s)
    }
}

/// CEF 다운로드 상태 → 엔진 상태. 끝난 상태가 먼저다 (완료와 취소가 같이 오면 완료)
pub(crate) fn download_state(
    complete: bool,
    canceled: bool,
    interrupted: bool,
    paused: bool,
    path: &Path,
) -> DownloadState {
    if complete {
        DownloadState::Done(path.to_path_buf())
    } else if canceled {
        DownloadState::Canceled
    } else if interrupted {
        DownloadState::Failed
    } else if paused {
        DownloadState::Paused
    } else {
        DownloadState::InProgress
    }
}

wrap_download_handler! {
    struct Downloads {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
    }

    impl DownloadHandler {
        // cef 크레이트의 기본 구현은 0(거부)을 돌려줘 모든 다운로드가 조용히 막힌다
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> ::std::os::raw::c_int {
            1
        }

        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            _download_item: Option<&mut DownloadItem>,
            suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0 };
            let mut s = self.shared.lock().unwrap();
            let _ = std::fs::create_dir_all(&s.download_dir);
            let path = unique_path(&s.download_dir, &text(suggested_name), &s.reserved);
            s.reserved.insert(path.clone());
            drop(s);
            callback.cont(Some(&CefString::from(path.to_string_lossy().as_ref())), 0);
            1
        }

        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = download_item else { return };
            let path = PathBuf::from(CefString::from(&item.full_path()).to_string());
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| CefString::from(&item.suggested_file_name()).to_string());
            let state = download_state(
                item.is_complete() == 1,
                item.is_canceled() == 1,
                item.is_interrupted() == 1,
                item.is_paused() == 1,
                &path,
            );
            let total = item.total_bytes();
            let id = item.id();
            let ev = PageEvent::Download {
                id,
                name,
                url: CefString::from(&item.url()).to_string(),
                received: item.received_bytes().max(0) as u64,
                total: (total > 0).then_some(total as u64),
                speed: item.current_speed().max(0) as u64,
                state: state.clone(),
            };
            let mut s = self.shared.lock().unwrap();
            let live = matches!(state, DownloadState::InProgress | DownloadState::Paused);
            if live {
                if let Some(cb) = callback {
                    s.download_callbacks.insert(id, cb.clone());
                }
                s.download_pages.insert(id, self.page);
            } else {
                if item.is_interrupted() == 1 {
                    // 왜 끊겼는지는 사용자 화면에 없으니 로그로 남긴다 (OS 보안 검사·디스크 등)
                    eprintln!("다운로드 {id} 끊김: {:?}", item.interrupt_reason());
                }
                s.download_callbacks.remove(&id);
                s.download_pages.remove(&id);
                s.reserved.remove(&path);
            }
            s.events.push((self.page, ev));
        }
    }
}

// --- 오른쪽 클릭: 엔진의 메뉴 대신 앱이 그린다 ---

/// CEF 플래그 비트 → 할 수 있는 편집
/// (C 열거형의 정수 형은 플랫폼마다 달라서 — Windows는 i32 — 플래그 형 그대로 받는다)
pub(crate) fn edit_can(bits: cef::sys::cef_context_menu_edit_state_flags_t) -> EditCan {
    use cef::sys::cef_context_menu_edit_state_flags_t as F;
    let has = |f: F| bits.0 & f.0 != 0;
    EditCan {
        undo: has(F::CM_EDITFLAG_CAN_UNDO),
        redo: has(F::CM_EDITFLAG_CAN_REDO),
        cut: has(F::CM_EDITFLAG_CAN_CUT),
        copy: has(F::CM_EDITFLAG_CAN_COPY),
        paste: has(F::CM_EDITFLAG_CAN_PASTE),
        select_all: has(F::CM_EDITFLAG_CAN_SELECT_ALL),
    }
}

fn some_text(s: String) -> Option<String> {
    (!s.trim().is_empty()).then_some(s)
}

wrap_context_menu_handler! {
    struct Menu {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
    }

    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut cef::Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            // 비운 메뉴는 CEF가 띄우지 않는다
            if let Some(m) = model {
                m.clear();
            }
            let Some(p) = params else { return };
            let media: cef::sys::cef_context_menu_media_type_t = p.media_type().into();
            let media = match media {
                cef::sys::cef_context_menu_media_type_t::CM_MEDIATYPE_IMAGE => MenuMedia::Image,
                cef::sys::cef_context_menu_media_type_t::CM_MEDIATYPE_VIDEO => MenuMedia::Video,
                cef::sys::cef_context_menu_media_type_t::CM_MEDIATYPE_AUDIO => MenuMedia::Audio,
                _ => MenuMedia::None,
            };
            let edit: cef::sys::cef_context_menu_edit_state_flags_t = p.edit_state_flags().into();
            let info = MenuInfo {
                x: p.xcoord() as f32,
                y: p.ycoord() as f32,
                link: some_text(CefString::from(&p.link_url()).to_string()),
                selection: CefString::from(&p.selection_text()).to_string(),
                editable: p.is_editable() == 1,
                src: if media == MenuMedia::None { None } else { some_text(CefString::from(&p.source_url()).to_string()) },
                media,
                can: edit_can(edit),
            };
            self.shared.lock().unwrap().events.push((self.page, PageEvent::ContextMenu(info)));
        }
    }
}

// --- 클라이언트: 페이지마다 하나 ---

wrap_client! {
    struct EveClient {
        render: RenderHandler,
        display: DisplayHandler,
        load: LoadHandler,
        life: LifeSpanHandler,
        requests: RequestHandler,
        downloads: DownloadHandler,
        menu: ContextMenuHandler,
    }

    impl Client {
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(self.menu.clone())
        }
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.render.clone())
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load.clone())
        }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life.clone())
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(self.requests.clone())
        }
        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(self.downloads.clone())
        }
    }
}

pub(crate) fn client(page: PageId, shared: Arc<Mutex<Shared>>, filter: Arc<RwLock<Option<RequestFilter>>>) -> Client {
    EveClient::new(
        super::render::handler(page, shared.clone()),
        Display::new(page, shared.clone()),
        Load::new(page, shared.clone()),
        Life::new(page, shared.clone(), filter.clone()),
        Requests::new(page, shared.clone(), filter),
        Downloads::new(page, shared.clone()),
        Menu::new(page, shared),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_state_prefers_finished_states() {
        let p = Path::new("/d/a.txt");
        assert_eq!(download_state(true, false, false, false, p), DownloadState::Done(p.into()));
        assert_eq!(download_state(true, true, false, false, p), DownloadState::Done(p.into()));
        assert_eq!(download_state(false, true, false, false, p), DownloadState::Canceled);
        assert_eq!(download_state(false, false, true, false, p), DownloadState::Failed);
        assert_eq!(download_state(false, false, false, true, p), DownloadState::Paused);
        assert_eq!(download_state(false, false, false, false, p), DownloadState::InProgress);
    }

    #[test]
    fn unique_path_numbers_taken_names_and_drops_folders() {
        let dir = std::env::temp_dir().join(format!("eve-unique-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut taken = HashSet::new();
        assert_eq!(unique_path(&dir, "a.txt", &taken), dir.join("a.txt"));
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        assert_eq!(unique_path(&dir, "a.txt", &taken), dir.join("a (1).txt"));
        taken.insert(dir.join("a (1).txt"));
        assert_eq!(unique_path(&dir, "a.txt", &taken), dir.join("a (2).txt"));
        assert_eq!(unique_path(&dir, "../../etc/passwd", &taken), dir.join("passwd"));
        assert_eq!(unique_path(&dir, "", &taken), dir.join("download"));
        assert_eq!(unique_path(&dir, "..", &taken), dir.join("download"));
        std::fs::write(dir.join("README"), "x").unwrap();
        assert_eq!(unique_path(&dir, "README", &taken), dir.join("README (1)"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn edit_flags_map_to_what_the_menu_can_do() {
        use cef::sys::cef_context_menu_edit_state_flags_t as F;
        let can = edit_can(F(F::CM_EDITFLAG_CAN_COPY.0 | F::CM_EDITFLAG_CAN_PASTE.0));
        assert!(can.copy && can.paste);
        assert!(!can.cut && !can.undo && !can.redo && !can.select_all);
        assert_eq!(edit_can(F(0)), EditCan::default());
    }

    #[test]
    fn feature_lists_are_merged_not_replaced() {
        // 크로미움은 같은 스위치가 여러 번이면 마지막 것만 쓴다 → CEF가 넣은 목록과 합쳐야 한다
        assert_eq!(merge_list("A,B", "B,C"), "A,B,C");
        assert_eq!(merge_list("", "C"), "C");
        assert_eq!(merge_list("A", ""), "A");
    }
}
