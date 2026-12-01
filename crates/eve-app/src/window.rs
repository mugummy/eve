//! 브라우저 창: 테두리 없는 winit 창 하나에 egui 크롬(탭·주소·창 버튼)과 Servo 웹 페이지를 합성한다.
//!
//! 그리기 순서 (servoshell과 같은 방식)
//! 1. 보통 탭의 웹뷰는 화면 밖 버퍼(`OffscreenRenderingContext`) 하나를 공유한다. 지금 보는 탭만 그린다.
//!    Peek·타일처럼 동시에 보여야 하는 웹뷰만 따로 버퍼를 쓴다
//! 2. egui가 크롬을 배치하고, 남은 콘텐츠 영역 크기로 웹뷰 크기를 맞춘다
//! 3. 콘텐츠 영역에 화면 밖 버퍼를 복사하고(`PaintCallback`), 그 위에 팔레트 같은 떠 있는 UI를 그린다
//!
//! 탭 수명 주기 (`docs/architecture.md` 3장, `eve-lifecycle`)
//! - 안 본 지 오래된 탭은 잠든다: 웹뷰를 내리고 주소·제목·썸네일·스크롤 위치만 남긴다
//! - 잠든 채로 오래되면 보관함으로 간다 (탭 목록에서 숨김, 팔레트·메모리 창에서 찾는다)
//! - Eve 전체 메모리가 예산을 넘으면 오래 안 본 탭부터 재운다
//! - 다시 켜면 모든 탭이 잠든 채로 복원되고, 보는 탭만 불러온다

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui_glow::{CallbackFn, EguiGlow};
use euclid::{Point2D, Rect as ERect, Scale, Size2D};
use eve_engine::servo_backend::{self, ReportSlot, servo};
use eve_engine::{EngineOptions, resolve_input};
use eve_lifecycle::{Guards, Lifecycle, Policy, TabState, Transition};
use eve_shield::Shield;
use eve_ui::dashboard::{self, DashUi, Dashboard, LocalTime};
use eve_ui::panes::{self, PaneAction};
use eve_ui::{
    Action, Backdrop, ChromeState, Command, Frame, HistoryView, Lamp, Look, MemoryView, Painted, Palette, SaveLogin,
    SiteView, TabView, WindowAction,
};
use eve_vault::Vault;
use servo::{
    CompositionEvent, CompositionState, CreateNewWebViewRequest, Cursor, DeviceIntRect, DeviceIntSize, DevicePoint,
    EventLoopWaker, ImeEvent, InputEvent, JSValue, LoadStatus, MouseButton, MouseButtonAction, MouseButtonEvent,
    MouseMoveEvent, NavigationRequest, OffscreenRenderingContext, RenderingContext, Servo, Theme, WebResourceLoad,
    WebResourceResponse, WebView, WebViewBuilder, WebViewDelegate, WebViewId, WheelDelta, WheelEvent, WheelMode,
    WindowRenderingContext,
};
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

use crate::keyutils::keyboard_event_from_winit;
use crate::settings::{self, ARCHIVE_MAX, SavedTab, Settings, SpaceCfg};
use crate::site::{self as sitejs, FieldKind, LoginSignal, Sites};
use crate::tabs::{self, Probe, Tab, TabId};
use crate::{cli, look};

mod agent;
#[allow(dead_code)] // 창을 옮기는 중 (계획 2 Task 6~9)
mod compose;
#[allow(dead_code)] // 창을 옮기는 중 (계획 2 Task 6~9)
mod hooks;
#[allow(dead_code)] // Task 6에서 창이 쓰기 시작한다
mod input;
#[allow(dead_code)] // Task 6에서 창이 쓰기 시작한다
mod pages;
mod update;

/// 수명 주기·예산 점검 주기
const TICK: Duration = Duration::from_secs(5);
/// 페이지에 보호 조건(소리·입력)과 스크롤 위치를 물어보는 주기
const PROBE_EVERY: Duration = Duration::from_secs(20);
/// Servo 메모리 보고서 주기 (메모리 표시를 켰을 때만)
const REPORT_EVERY: Duration = Duration::from_secs(10);

pub fn run(url: Option<String>, profile: Option<PathBuf>, options: EngineOptions) -> Result<(), Box<dyn Error>> {
    servo_backend::install_crypto_provider();
    let url = url.map(|u| Url::parse(&u)).transpose()?;
    let event_loop = EventLoop::with_user_event().build()?;
    let dir = profile.or_else(settings::default_dir);
    let mut app = App::Starting { waker: Waker(event_loop.create_proxy()), url, dir, options };
    event_loop.run_app(&mut app)?;
    Ok(())
}

enum App {
    Starting { waker: Waker, url: Option<Url>, dir: Option<PathBuf>, options: EngineOptions },
    Running(Box<Browser>),
    Done,
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let App::Starting { waker, url, dir, options } = self else { return };
        match Browser::new(event_loop, waker.clone(), url.clone(), dir.clone(), options) {
            Ok(b) => *self = App::Running(Box::new(b)),
            Err(e) => {
                eprintln!("창을 준비하지 못했습니다: {e}");
                *self = App::Done;
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: Wake) {
        if let App::Running(b) = self {
            b.servo.spin_event_loop();
        }
    }

    /// 이벤트를 다 처리한 뒤: egui가 정한 다음 그리기 시각까지 잠든다 (가만히 있으면 그리지 않는다)
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let App::Running(b) = self else { return };
        let due = *b.repaint_at.lock().unwrap_or_else(|e| e.into_inner());
        match due {
            Some(t) if t <= Instant::now() => {
                *b.repaint_at.lock().unwrap_or_else(|e| e.into_inner()) = None;
                b.window.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(t) => event_loop.set_control_flow(ControlFlow::WaitUntil(t)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let App::Running(b) = self else { return };
        if b.on_window_event(event) == Flow::Exit {
            b.save();
            *self = App::Done;
            event_loop.exit();
        }
    }
}

#[derive(PartialEq, Eq)]
enum Flow {
    Continue,
    Exit,
}

/// Servo가 웹뷰 일을 알려 주는 곳. 모든 탭이 하나를 공유한다.
struct Delegate {
    window: Rc<Window>,
    offscreen: Rc<OffscreenRenderingContext>,
    created: RefCell<Vec<WebView>>,
    closed: RefCell<Vec<WebViewId>>,
    /// 다 불러온 페이지 (주소, 제목) → 방문 기록
    visited: RefCell<Vec<(String, String)>>,
    cursor: Cell<Cursor>,
    /// Shift를 누른 채 링크를 누르면 이동 대신 미리보기(Peek)
    shift: Cell<bool>,
    /// 미리보기 웹뷰 (그 안의 링크는 Peek로 가로채지 않는다)
    peek_id: Cell<Option<WebViewId>>,
    peek_requests: RefCell<Vec<Url>>,
    /// 마우스를 올린 링크 주소
    status: RefCell<Option<String>>,
    /// 광고·추적 차단
    shield: RefCell<Shield>,
    /// 페이지마다 막은 요청 수
    blocked: RefCell<HashMap<WebViewId, u32>>,
    /// 사이트별 꾸미기
    sites: RefCell<Sites>,
    /// 로그인 폼 감시 (비밀번호 보관함을 열었을 때만)
    watch_logins: Cell<bool>,
    /// 페이지가 보낸 로그인 신호 (웹뷰, 그때 주소, 신호)
    logins: RefCell<Vec<(WebViewId, String, LoginSignal)>>,
    /// 웹 페이지 다크 모드 (전체). 사이트별 예외는 `sites`
    web_dark: Cell<bool>,
    /// 웹뷰마다 마지막으로 알린 밝기 (같은 값을 다시 보내지 않는다: 보내면 Servo가 다시 그리며
    /// 불러오기 상태를 또 알려 끝없이 돌 수 있다)
    sent_theme: RefCell<HashMap<WebViewId, Theme>>,
    /// AI가 만든 확장 (페이지를 열 때 맞는 것을 넣는다)
    exts: RefCell<Vec<eve_ai::ext::Extension>>,
}

impl Delegate {
    /// 이 페이지를 어둡게 볼지 (사이트 예외 > 전체 설정). http(s) 페이지만
    fn dark_for(&self, webview: &WebView) -> Option<bool> {
        let url = webview.url()?;
        if !url.scheme().starts_with("http") {
            return None;
        }
        let host = eve_shield::host_of(url.as_str());
        Some(sitejs::dark_for(self.web_dark.get(), self.sites.borrow().get(&host)))
    }

    /// 사이트에 밝기를 알린다 (다크 모드를 지원하는 사이트는 스스로 어두워진다)
    fn send_theme(&self, webview: &WebView) {
        let dark = self.dark_for(webview).unwrap_or(false);
        let theme = if dark { Theme::Dark } else { Theme::Light };
        let prev = self.sent_theme.borrow_mut().insert(webview.id(), theme);
        // 처음 만든 웹뷰는 밝게 시작하므로 Light는 보낼 필요가 없다
        if prev != Some(theme) && (prev.is_some() || theme == Theme::Dark) {
            webview.notify_theme_change(theme);
        }
    }

    /// 다크 모드를 지금 바로 켜거나 끈다 (다시 불러오지 않음)
    fn apply_dark(&self, webview: &WebView) {
        let Some(dark) = self.dark_for(webview) else { return };
        self.send_theme(webview);
        webview.evaluate_javascript(sitejs::dark_js(dark), |_| {});
    }

    /// 요소 숨기기·사이트 꾸미기·로그인 감시 스크립트를 페이지에 넣는다
    fn inject(&self, webview: &WebView) {
        let Some(url) = webview.url().map(|u| u.to_string()) else { return };
        if !url.starts_with("http") {
            return;
        }
        let host = eve_shield::host_of(&url);
        let hide = self.shield.borrow().hide_css(&url);
        let sites = self.sites.borrow();
        if let Some(js) = sitejs::page_script(hide.as_deref(), sites.get(&host)) {
            webview.evaluate_javascript(js, |_| {});
        }
        if sitejs::dark_for(self.web_dark.get(), sites.get(&host)) {
            webview.evaluate_javascript(sitejs::dark_js(true), |_| {});
        }
        if self.watch_logins.get() {
            webview.evaluate_javascript(sitejs::LOGIN_WATCH_JS, |_| {});
        }
        if let Some(js) = eve_ai::ext::page_script(&self.exts.borrow(), &url) {
            webview.evaluate_javascript(js, |_| {});
        }
    }
}

impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.window.request_redraw();
    }
    fn notify_page_title_changed(&self, _: WebView, _: Option<String>) {
        self.window.request_redraw();
    }
    fn notify_url_changed(&self, _: WebView, _: Url) {
        self.window.request_redraw();
    }
    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        match status {
            LoadStatus::Started => {
                self.blocked.borrow_mut().insert(webview.id(), 0);
                self.send_theme(&webview);
            }
            LoadStatus::HeadParsed => self.inject(&webview),
            LoadStatus::Complete => {
                self.inject(&webview);
                // 어느 사이트에나 쓰는 클래스·ID 숨기기 규칙: 페이지에 쓰인 것을 물어본다
                if let Some(url) = webview.url()
                    && url.scheme().starts_with("http")
                    && self.shield.borrow().active_on(url.as_str())
                {
                    webview.evaluate_javascript(eve_shield::COLLECT_JS, |_| {});
                }
                if let Some(url) = webview.url() {
                    self.visited.borrow_mut().push((url.to_string(), webview.page_title().unwrap_or_default()));
                }
            }
            LoadStatus::Stopped => {}
        }
        self.window.request_redraw();
    }
    /// 광고·추적 요청을 받기 전에 막는다 (페이지 자체 이동은 막지 않는다)
    fn load_web_resource(&self, webview: WebView, load: WebResourceLoad) {
        if load.request.is_for_main_frame {
            return;
        }
        let Some(page) = webview.url() else { return };
        let dest = format!("{:?}", load.request.destination);
        let block = self.shield.borrow().should_block(load.request.url.as_str(), page.as_str(), &dest);
        if block {
            *self.blocked.borrow_mut().entry(webview.id()).or_default() += 1;
            let url = load.request.url.clone().into_url();
            load.intercept(WebResourceResponse::new(url)).cancel();
            self.window.request_redraw();
        }
    }
    /// 페이지 콘솔 메시지: 로그인 감시 스크립트의 신호만 쓴다 (나머지는 보여 주지 않는다)
    fn show_console_message(&self, webview: WebView, _level: servo::ConsoleLogLevel, message: String) {
        // 진단: EVE_DEBUG가 있으면 Eve 스크립트의 진단 메시지만 출력 (로그인 신호는 절대 출력하지 않는다)
        if message.starts_with("__eve_dbg__") && std::env::var_os("EVE_DEBUG").is_some() {
            eprintln!("{message}");
            return;
        }
        if let Some((classes, ids)) = eve_shield::parse_collected(&message) {
            let Some(url) = webview.url() else { return };
            if let Some(css) = self.shield.borrow().generic_css(url.as_str(), &classes, &ids) {
                let js = format!(
                    "(function(){{var s=document.getElementById('eve-generic');if(!s){{s=document.createElement('style');\
s.id='eve-generic';(document.head||document.documentElement).appendChild(s);}}s.textContent={};}})()",
                    sitejs::js_string(&css)
                );
                webview.evaluate_javascript(js, |_| {});
            }
            return;
        }
        if let Some(sig) = sitejs::parse_login_signal(&message)
            && let Some(url) = webview.url()
        {
            self.logins.borrow_mut().push((webview.id(), url.to_string(), sig));
            self.window.request_redraw();
        }
    }
    fn notify_history_changed(&self, _: WebView, _: Vec<Url>, _: usize) {
        self.window.request_redraw();
    }
    fn notify_cursor_changed(&self, _: WebView, cursor: Cursor) {
        self.cursor.set(cursor);
        self.window.request_redraw();
    }
    /// `window.open`이나 `target="_blank"` 링크: 새 탭으로 연다
    fn request_create_new(&self, parent: WebView, request: CreateNewWebViewRequest) {
        let webview = request.builder(self.offscreen.clone()).delegate(parent.delegate()).build();
        self.created.borrow_mut().push(webview);
        self.window.request_redraw();
    }
    fn request_navigation(&self, webview: WebView, request: NavigationRequest) {
        if self.shift.get() && self.peek_id.get() != Some(webview.id()) && webview.url().is_some() {
            self.peek_requests.borrow_mut().push(request.url.clone());
            request.deny();
            self.window.request_redraw();
        } else {
            request.allow();
        }
    }
    fn notify_status_text_changed(&self, _: WebView, status: Option<String>) {
        *self.status.borrow_mut() = status;
        self.window.request_redraw();
    }
    fn notify_closed(&self, webview: WebView) {
        self.closed.borrow_mut().push(webview.id());
        self.window.request_redraw();
    }
}

/// 공간: 탭 묶음과 그 모양. 쿠키·로그인 분리는 엔진 지원이 필요해 아직이다 (`docs/phase2.md`)
struct Space {
    name: String,
    theme: String,
    file: Option<String>,
    /// 지금 공간이면 비어 있다 (탭은 `Browser::tabs`에 있다)
    tabs: Vec<Tab>,
    active: usize,
    tiles: Vec<TabId>,
    ratio: [f32; 2],
    dash: Dashboard,
    archive: Vec<SavedTab>,
}

impl Space {
    fn new(name: String, theme: String) -> Self {
        Space {
            name,
            theme,
            file: None,
            tabs: Vec::new(),
            active: 0,
            tiles: Vec::new(),
            ratio: [0.5, 0.5],
            dash: Dashboard::default(),
            archive: Vec::new(),
        }
    }
}

/// 이번 프레임에 웹 페이지 자리에 그릴 것
enum View {
    Dashboard,
    /// 웹뷰와, 깨우는 중이면 그 위에 덮을 썸네일
    Single(WebView, Option<egui::TextureHandle>),
    /// 타일: 웹뷰들과 포커스된 칸
    Tiles(Vec<WebView>, usize),
}

struct Browser {
    window: Rc<Window>,
    /// egui가 원하는 다음 그리기 시각
    repaint_at: Arc<Mutex<Option<Instant>>>,
    window_ctx: Rc<WindowRenderingContext>,
    offscreen: Rc<OffscreenRenderingContext>,
    servo: Servo,
    egui: EguiGlow,
    palette: Palette,
    chrome: ChromeState,
    delegate: Rc<Delegate>,
    /// 지금 공간의 탭. 다른 공간의 탭은 `spaces[i].tabs`에 둔다
    tabs: Vec<Tab>,
    active: usize,
    spaces: Vec<Space>,
    cur_space: usize,
    backdrop: Option<Backdrop>,
    /// 지금 배경을 만든 재료 (같으면 다시 만들지 않는다)
    look_key: String,
    history: Vec<HistoryView>,
    dir: Option<PathBuf>,
    /// 마지막으로 저장한 설정 (바뀌었을 때만 쓴다)
    saved: String,
    history_dirty: bool,
    /// 웹 페이지 영역 (논리 픽셀)
    content: egui::Rect,
    /// 페이지 위에 떠 있는 UI
    covers: Vec<egui::Rect>,
    /// 공용 렌더링 영역이 아닌 웹뷰 (Peek·타일): 웹뷰마다 따로 그려야 동시에 보인다
    ctx_of: HashMap<WebViewId, Rc<OffscreenRenderingContext>>,
    /// 보이게 해 둔 웹뷰 (나머지는 숨겨서 그리기를 멈춘다)
    shown: HashSet<WebViewId>,
    /// 이번 프레임에 그린 웹 페이지 자리 (마우스를 보낼 곳). Peek가 열려 있으면 Peek만
    hits: Vec<(egui::Rect, WebView)>,
    tiles: Vec<TabId>,
    ratio: [f32; 2],
    peek: Option<WebView>,
    dash_ui: DashUi,
    // 수명 주기와 메모리
    life: Lifecycle,
    next_id: TabId,
    started: Instant,
    probes: Rc<RefCell<HashMap<TabId, Probe>>>,
    last_tick: Instant,
    last_probe: Instant,
    last_report: Instant,
    report: Option<ReportSlot>,
    /// Eve 전체 비공유 메모리 (OS가 잰 값)
    mem_total: u64,
    /// 페이지 주소별 메모리 (Servo 보고서)
    tab_mem: HashMap<String, u64>,
    show_memory: bool,
    sleep_after_min: u32,
    archive_after_h: u32,
    budget_mb: u32,
    budget: u64,
    /// 탭을 재운 뒤 잠시 있다가 할당기에 남은 메모리를 OS에 돌려준다
    trim_at: Option<Instant>,
    /// 필터 목록을 새로 받는 중이면 결과가 올 곳
    shield_update: Option<Receiver<Result<usize, String>>>,
    /// 비밀번호 보관함 (프로필 폴더가 있을 때)
    vault: Option<Vault>,
    /// 저장할지 묻는 로그인 (출처, 아이디, 비밀번호)
    pending_login: Option<(String, String, String)>,
    /// 이번 실행에서 "안 함"을 누른 (출처, 아이디)
    login_declined: HashSet<(String, String)>,
    /// 비밀번호 저장을 묻지 않을 출처
    never_save: Vec<String>,
    /// 포커스된 로그인 칸 (웹뷰, 그때 주소, 종류, 칸 자리)
    field_hint: Option<(WebViewId, String, FieldKind, [f32; 4])>,
    /// 새 비밀번호 칸에 제안할 강력한 비밀번호
    generated_pw: Option<String>,
    /// 비밀번호 칸이 있는 페이지 (웹뷰, 그때 주소)
    login_pages: HashMap<WebViewId, String>,
    cursor_pos: PhysicalPosition<f64>,
    modifiers: ModifiersState,
    resize_dir: Option<ResizeDirection>,
    ime_for_page: bool,
    title: String,
    /// AI 패널·에이전트
    ai: agent::Ai,
    /// 배경 그림을 창 전체에도 깐다 (끄면 새 탭 대시보드 안에만)
    window_wallpaper: bool,
    /// 창 유리를 쓸 수 있는 OS인가 (투명 창으로 만들었는가). 켬/끔은 유리 효과(`chrome.glass`)를 따른다
    glass_ok: bool,
    /// 유리 카드 안에 비칠 흐린 바탕화면, 그리고 그것을 읽는 중인 스레드
    desk: Option<eve_ui::backdrop::Desk>,
    desk_rx: Option<Receiver<Option<(eve_ui::wallpaper::Image, egui::Vec2)>>>,
    /// 업데이트 확인·설치와 알림 카드
    upd: update::Updater,
}

/// 창 아이콘 (작업 표시줄·Alt+Tab). macOS는 앱 묶음의 아이콘을 쓴다
fn window_icon() -> Option<winit::window::Icon> {
    let img = image::load_from_memory(include_bytes!("../../../assets/icon/eve-64.png")).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    winit::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}

fn policy(sleep_after_min: u32, archive_after_h: u32) -> Policy {
    Policy {
        // 동결은 Servo에 아직 해당 기능이 없어 표시만 바뀐다 (숨긴 탭은 이미 그리기를 멈춘다)
        freeze_after: Duration::from_secs(60),
        sleep_after: (sleep_after_min > 0).then(|| Duration::from_secs(sleep_after_min as u64 * 60)),
        archive_after: (archive_after_h > 0).then(|| Duration::from_secs(archive_after_h as u64 * 3600)),
    }
}

/// 예산: 설정값(MB), 0이면 RAM의 25% (`docs/architecture.md` 4장)
fn budget_bytes(budget_mb: u32) -> u64 {
    if budget_mb > 0 {
        budget_mb as u64 * 1024 * 1024
    } else {
        eve_memory::system_total().map(|t| t / 4).unwrap_or(4 << 30)
    }
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Browser {
    fn new(
        event_loop: &ActiveEventLoop,
        waker: Waker,
        url: Option<Url>,
        dir: Option<PathBuf>,
        options: &EngineOptions,
    ) -> Result<Self, Box<dyn Error>> {
        let attrs = Window::default_attributes()
            .with_title("Eve")
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(1280.0, 800.0))
            .with_min_inner_size(LogicalSize::new(640.0, 400.0))
            // 창 유리를 쓸 수 있으면 투명 창으로 만든다 (켜고 끄는 것은 실행 중에도 된다)
            .with_transparent(crate::glass::available());
        let window = Rc::new(event_loop.create_window(attrs.with_window_icon(window_icon()))?);
        let window_ctx = Rc::new(
            WindowRenderingContext::new(event_loop.display_handle()?, window.window_handle()?, window.inner_size())
                .map_err(|e| format!("렌더링 영역: {e:?}"))?,
        );
        let offscreen = Rc::new(window_ctx.offscreen_context(window.inner_size()));
        offscreen.make_current().map_err(|e| format!("렌더링 영역 활성화: {e:?}"))?;

        let egui = EguiGlow::new(event_loop, offscreen.glow_gl_api(), None, None, false);
        let font = eve_ui::fonts::install(&egui.egui_ctx);
        if font.is_none() {
            eprintln!("한글 글꼴을 찾지 못했습니다. UI의 한글이 보이지 않을 수 있습니다.");
        }
        let palette = Palette::default_dark();
        palette.apply(&egui.egui_ctx);
        egui.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        window.set_ime_allowed(true);

        // egui가 다시 그려 달라고 하면 그 시각을 적어 두고, 바로 그려야 하면 이벤트 루프를 깨운다.
        // (예전에는 "언젠가 그려야 함"을 "지금 그려야 함"으로 다뤄 쉬지 않고 다시 그렸다)
        let repaint_at: Arc<Mutex<Option<Instant>>> = Arc::default();
        {
            let (at, proxy) = (repaint_at.clone(), waker.0.clone());
            egui.egui_ctx.set_request_repaint_callback(move |info| {
                let when = Instant::now() + info.delay.min(Duration::from_secs(3600));
                let mut g = at.lock().unwrap_or_else(|e| e.into_inner());
                if g.is_none_or(|t| when < t) {
                    *g = Some(when);
                }
                if info.delay.is_zero() {
                    let _ = proxy.send_event(Wake);
                }
            });
        }
        let servo = servo_backend::build_servo(Box::new(waker), options);
        let delegate = Rc::new(Delegate {
            window: window.clone(),
            offscreen: offscreen.clone(),
            created: RefCell::default(),
            closed: RefCell::default(),
            visited: RefCell::default(),
            cursor: Cell::new(Cursor::Default),
            shift: Cell::new(false),
            peek_id: Cell::new(None),
            peek_requests: RefCell::default(),
            status: RefCell::default(),
            shield: RefCell::new(Shield::fallback()),
            blocked: RefCell::default(),
            sites: RefCell::default(),
            watch_logins: Cell::new(false),
            logins: RefCell::default(),
            web_dark: Cell::new(false),
            sent_theme: RefCell::default(),
            exts: RefCell::default(),
        });
        let cfg = dir
            .as_deref()
            .and_then(|d| settings::read(d, "settings.txt"))
            .map(|t| Settings::parse(&t))
            .unwrap_or_default();
        let history = dir
            .as_deref()
            .and_then(|d| settings::read(d, "history.tsv"))
            .map(|t| settings::parse_history(&t))
            .unwrap_or_default();
        // 광고 차단: 캐시 → 받아 둔 목록 → 기본 목록. 목록이 오래됐으면 뒤에서 새로 받는다
        let mut shield = eve_shield::load(dir.as_deref());
        shield.enabled = cfg.shield;
        for h in &cfg.shield_allow {
            shield.set_allowed(h, true);
        }
        *delegate.shield.borrow_mut() = shield;
        *delegate.sites.borrow_mut() = cfg.sites.clone();
        delegate.web_dark.set(cfg.web_dark);
        let shield_update = dir.clone().filter(|d| eve_shield::needs_update(d)).map(|d| {
            let (tx, rx) = channel();
            std::thread::Builder::new()
                .name("eve-filter-update".into())
                .spawn(move || {
                    let _ = tx.send(eve_shield::update(&d));
                })
                .ok();
            rx
        });
        let vault = dir.as_deref().and_then(|d| match Vault::open(d) {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("비밀번호 보관함을 열지 못했습니다: {e}");
                None
            }
        });
        delegate.watch_logins.set(vault.is_some());
        let ai = agent::Ai::new(cfg.ai.clone(), cfg.ai_perms.clone(), dir.as_deref());
        *delegate.exts.borrow_mut() = ai.load_extensions();
        let mut chrome = ChromeState::default();
        chrome.layout = cfg.layout;
        chrome.sidebar_expanded = cfg.sidebar;
        chrome.focus = cfg.focus;
        chrome.glass = cfg.glass;
        if cfg.controls_right {
            chrome.controls = eve_ui::ControlsSide::Right;
        }

        // 지난 세션의 탭은 모두 잠든 채로 복원한다 (보는 탭만 불러온다)
        let mut life = Lifecycle::new(policy(cfg.sleep_after_min, cfg.archive_after_h));
        let mut next_id: TabId = 1;
        let spaces: Vec<Space> = cfg
            .spaces
            .iter()
            .map(|sp| {
                let tabs: Vec<Tab> = sp
                    .tabs
                    .iter()
                    .map(|t| {
                        let id = next_id;
                        next_id += 1;
                        life.open_asleep(id, Duration::ZERO);
                        Tab::asleep(id, t.url.clone(), t.title.clone())
                    })
                    .collect();
                let tiles = sp.tiles.iter().filter_map(|&k| tabs.get(k)).map(|t| t.id).collect();
                Space {
                    file: sp.file.clone(),
                    active: sp.active,
                    tabs,
                    tiles,
                    ratio: sp.ratio,
                    dash: sp.dash.clone(),
                    archive: sp.archive.clone(),
                    ..Space::new(sp.name.clone(), sp.theme.clone())
                }
            })
            .collect();
        let now = Instant::now();
        let mut b = Browser {
            repaint_at,
            window,
            window_ctx,
            offscreen,
            servo,
            egui,
            palette,
            chrome,
            delegate,
            tabs: Vec::new(),
            active: 0,
            spaces,
            cur_space: usize::MAX,
            backdrop: None,
            look_key: String::new(),
            history_dirty: false,
            history,
            dir,
            saved: String::new(),
            content: egui::Rect::NOTHING,
            covers: Vec::new(),
            ctx_of: HashMap::new(),
            shown: HashSet::new(),
            hits: Vec::new(),
            tiles: Vec::new(),
            ratio: [0.5, 0.5],
            peek: None,
            dash_ui: DashUi::default(),
            life,
            next_id,
            started: now,
            probes: Rc::default(),
            last_tick: now,
            last_probe: now,
            last_report: now - REPORT_EVERY,
            report: None,
            mem_total: 0,
            tab_mem: HashMap::new(),
            show_memory: cfg.show_memory,
            sleep_after_min: cfg.sleep_after_min,
            archive_after_h: cfg.archive_after_h,
            budget_mb: cfg.budget_mb,
            budget: budget_bytes(cfg.budget_mb),
            trim_at: None,
            shield_update,
            vault,
            pending_login: None,
            login_declined: HashSet::new(),
            never_save: cfg.never_save.clone(),
            field_hint: None,
            generated_pw: None,
            login_pages: HashMap::new(),
            cursor_pos: PhysicalPosition::new(0.0, 0.0),
            modifiers: ModifiersState::empty(),
            resize_dir: None,
            ime_for_page: true,
            title: String::new(),
            ai,
            window_wallpaper: cfg.window_wallpaper,
            glass_ok: false,
            desk: None,
            desk_rx: None,
            upd: update::Updater::new(cfg.update_check, cfg.update_last, cfg.update_skip.clone()),
        };
        b.update_on_start();
        b.glass_ok = crate::glass::available();
        if b.chrome.glass && b.glass_ok {
            b.load_desktop();
        }
        // 주소를 받았으면 새 탭으로 더한다. 열 탭이 하나도 없으면 기본 페이지
        let first = cfg.active_space.min(b.spaces.len() - 1);
        let start =
            url.or_else(|| b.spaces[first].tabs.is_empty().then(|| Url::parse(cli::DEFAULT_URL).expect("고정 주소")));
        if let Some(u) = start {
            let tab = b.make_tab(u);
            let sp = &mut b.spaces[first];
            sp.tabs.push(tab);
            sp.active = sp.tabs.len() - 1;
        }
        b.enter_space(first);
        b.saved = b.settings().to_text();
        Ok(b)
    }

    /// 창 유리용 바탕화면 그림을 뒤에서 읽기 시작한다 (경로는 메인 스레드에서 OS에 묻는다)
    fn load_desktop(&mut self) {
        if self.desk_rx.is_some() {
            return;
        }
        let Some(path) = crate::glass::desktop_wallpaper() else { return };
        let scale = self.scale();
        let (mw, mh, monitor) = match self.window.current_monitor() {
            Some(m) => {
                let s = m.size();
                (s.width, s.height, egui::vec2(s.width as f32 / scale, s.height as f32 / scale))
            }
            None => (1920, 1080, egui::vec2(1920.0 / scale, 1080.0 / scale)),
        };
        let (tx, rx) = channel();
        let repaint = self.egui.egui_ctx.clone();
        std::thread::Builder::new()
            .name("eve-desktop".into())
            .spawn(move || {
                let img = crate::glass::load_desktop(&path, mw, mh);
                if img.is_none() {
                    eprintln!("바탕화면 그림을 읽지 못했습니다: {}", path.display());
                }
                let _ = tx.send(img.map(|i| (i, monitor)));
                repaint.request_repaint();
            })
            .ok();
        self.desk_rx = Some(rx);
    }

    /// 다 읽었으면 텍스처로 만들고, 창이 모니터의 어디에 있는지 맞춘다
    fn poll_desktop(&mut self) {
        if let Some(rx) = &self.desk_rx
            && let Ok(r) = rx.try_recv()
        {
            if let Some((img, monitor)) = r {
                self.desk = Some(eve_ui::backdrop::Desk::new(&self.egui.egui_ctx, &img, monitor));
            }
            // 실패해도 다시 묻지 않는다 (반투명 카드로 그린다). 유리 효과를 다시 켜면 다시 시도한다
            self.desk_rx = None;
        }
        let Some(d) = self.desk.as_mut() else { return };
        let scale = self.window.scale_factor() as f32;
        if let (Ok(pos), Some(m)) = (self.window.inner_position(), self.window.current_monitor()) {
            let mp = m.position();
            d.origin = egui::pos2((pos.x - mp.x) as f32 / scale, (pos.y - mp.y) as f32 / scale);
            d.monitor = egui::vec2(m.size().width as f32 / scale, m.size().height as f32 / scale);
        }
    }

    fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
    }

    fn now(&self) -> Duration {
        self.started.elapsed()
    }

    fn build_webview(&self, url: Url) -> WebView {
        let webview = WebViewBuilder::new(&self.servo, self.offscreen.clone() as Rc<dyn RenderingContext>)
            .url(url)
            .hidpi_scale_factor(Scale::new(self.scale()))
            .delegate(self.delegate.clone())
            .build();
        webview.hide();
        webview
    }

    /// 따로 그리는 웹뷰 (Peek·타일). 이 웹뷰가 닫히면 그 렌더링 영역과 메모리도 해제된다
    fn build_own(&mut self, url: Url) -> WebView {
        let ctx = Rc::new(self.window_ctx.offscreen_context(self.window.inner_size()));
        let webview = WebViewBuilder::new(&self.servo, ctx.clone() as Rc<dyn RenderingContext>)
            .url(url)
            .hidpi_scale_factor(Scale::new(self.scale()))
            .delegate(self.delegate.clone())
            .build();
        webview.hide();
        self.ctx_of.insert(webview.id(), ctx);
        webview
    }

    fn ctx(&self, wv: &WebView) -> Rc<OffscreenRenderingContext> {
        self.ctx_of.get(&wv.id()).cloned().unwrap_or_else(|| self.offscreen.clone())
    }

    /// 웹뷰를 놓아 준다 (닫거나 재울 때). 따로 그리던 영역도 함께
    fn forget(&mut self, id: WebViewId) {
        self.ctx_of.remove(&id);
        self.shown.remove(&id);
    }

    fn alloc_id(&mut self) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// 깨어 있는 새 탭 (목록에는 아직 넣지 않는다)
    fn make_tab(&mut self, url: Url) -> Tab {
        let id = self.alloc_id();
        let wv = self.build_webview(url);
        let now = self.now();
        self.life.open(id, now);
        Tab::awake(id, wv)
    }

    fn new_tab(&mut self, url: Url) {
        let tab = self.make_tab(url);
        self.tabs.push(tab);
        self.activate(self.tabs.len() - 1);
    }

    fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// 어느 공간에 있든 탭을 찾는다
    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        if let Some(i) = self.index_of(id) {
            return self.tabs.get_mut(i);
        }
        self.spaces.iter_mut().flat_map(|s| s.tabs.iter_mut()).find(|t| t.id == id)
    }

    fn active_webview(&self) -> Option<WebView> {
        self.tabs.get(self.active).and_then(|t| t.wv.clone())
    }

    /// 지금 화면에 보이는 탭들 (타일이면 타일 전부)
    fn visible_ids(&self) -> Vec<TabId> {
        let Some(a) = self.tabs.get(self.active) else { return Vec::new() };
        if self.tiles.len() >= 2 && self.tiles.contains(&a.id) { self.tiles.clone() } else { vec![a.id] }
    }

    fn focus_life(&mut self) {
        let Some(a) = self.tabs.get(self.active).map(|t| t.id) else { return };
        let visible = self.visible_ids();
        let now = self.now();
        self.life.focus(a, &visible, now);
    }

    /// 공간 `i`로 들어간다. 지금 탭은 먼저 `spaces[cur_space]`에 넣어 두어야 한다 (`switch_space`가 한다)
    fn enter_space(&mut self, i: usize) {
        let i = i.min(self.spaces.len() - 1);
        self.cur_space = i;
        self.tabs = std::mem::take(&mut self.spaces[i].tabs);
        self.tiles = std::mem::take(&mut self.spaces[i].tiles);
        self.ratio = self.spaces[i].ratio;
        let want = self.spaces[i].active.min(self.tabs.len().saturating_sub(1));
        if self.tabs.is_empty() {
            self.active = 0;
            self.new_tab(Url::parse("about:blank").expect("고정 주소"));
            self.open_address();
        } else {
            self.active = usize::MAX;
            self.activate(want);
        }
        self.refresh_look();
    }

    fn switch_space(&mut self, i: usize) {
        if i == self.cur_space || i >= self.spaces.len() {
            return;
        }
        self.close_peek();
        self.capture_thumb(self.active);
        for t in &self.tabs {
            if let Some(w) = &t.wv {
                w.set_focused(false);
                if self.shown.remove(&w.id()) {
                    w.hide();
                }
            }
        }
        let cur = &mut self.spaces[self.cur_space];
        cur.tabs = std::mem::take(&mut self.tabs);
        cur.tiles = std::mem::take(&mut self.tiles);
        cur.ratio = self.ratio;
        cur.active = self.active;
        self.enter_space(i);
    }

    fn new_space(&mut self) {
        let n = self.spaces.len() + 1;
        // 다음 기본 테마로 (공간마다 다른 색이면 지금 어느 공간인지 바로 보인다)
        let used: Vec<&str> = self.spaces.iter().map(|s| s.theme.as_str()).collect();
        let theme = eve_ui::wallpaper::BUILTIN.iter().map(|(id, _)| *id).find(|id| !used.contains(id)).unwrap_or("ink");
        self.spaces.push(Space::new(format!("공간 {n}"), theme.into()));
        self.switch_space(self.spaces.len() - 1);
    }

    fn close_space(&mut self) {
        if self.spaces.len() < 2 {
            return;
        }
        self.close_peek();
        for t in std::mem::take(&mut self.tabs) {
            self.life.close(t.id);
            if let Some(w) = t.wv {
                self.forget(w.id());
            }
        }
        self.spaces.remove(self.cur_space);
        let next = self.cur_space.saturating_sub(1);
        self.enter_space(next);
    }

    /// 지금 공간의 배경과 색을 맞춘다 (바뀐 경우만)
    fn refresh_look(&mut self) {
        let sp = &self.spaces[self.cur_space];
        let key = format!("{}|{}", sp.theme, sp.file.clone().unwrap_or_default());
        if key == self.look_key {
            return;
        }
        match look::build(&self.egui.egui_ctx, &sp.theme, sp.file.as_deref()) {
            Ok((pal, bd)) => {
                self.palette = pal;
                pal.apply(&self.egui.egui_ctx);
                self.backdrop = Some(bd);
                self.look_key = key;
            }
            Err(e) => {
                eprintln!("{e}");
                // 그림을 못 열면 기본 테마로 되돌린다
                let sp = &mut self.spaces[self.cur_space];
                if sp.theme == "file" {
                    sp.theme = "ink".into();
                    sp.file = None;
                    self.refresh_look();
                }
            }
        }
        self.window.request_redraw();
    }

    fn settings(&self) -> Settings {
        let spaces = self
            .spaces
            .iter()
            .enumerate()
            .map(|(i, sp)| {
                let (list, active, tiles, ratio) = if i == self.cur_space {
                    (&self.tabs, self.active, &self.tiles, self.ratio)
                } else {
                    (&sp.tabs, sp.active, &sp.tiles, sp.ratio)
                };
                // 빈 탭(새 탭)은 저장하지 않는다. 번호가 당겨지므로 타일·선택 번호도 맞춘다
                let kept: Vec<&Tab> = list.iter().filter(|t| !t.is_blank()).collect();
                let tiles: Vec<usize> = tiles.iter().filter_map(|id| kept.iter().position(|t| t.id == *id)).collect();
                let active_id = list.get(active).map(|t| t.id);
                let active = kept.iter().position(|t| Some(t.id) == active_id).unwrap_or(0);
                SpaceCfg {
                    name: sp.name.clone(),
                    theme: sp.theme.clone(),
                    file: sp.file.clone(),
                    active,
                    tabs: kept.iter().map(|t| SavedTab::new(&t.url, &t.title)).collect(),
                    archive: sp.archive.clone(),
                    dash: sp.dash.clone(),
                    tiles: if tiles.len() >= 2 { tiles } else { Vec::new() },
                    ratio,
                }
            })
            .collect();
        Settings {
            layout: self.chrome.layout,
            sidebar: self.chrome.sidebar_expanded,
            focus: self.chrome.focus,
            glass: self.chrome.glass,
            spaces,
            active_space: self.cur_space,
            show_memory: self.show_memory,
            sleep_after_min: self.sleep_after_min,
            archive_after_h: self.archive_after_h,
            budget_mb: self.budget_mb,
            shield: self.delegate.shield.borrow().enabled,
            shield_allow: self.delegate.shield.borrow().allowed_sites().cloned().collect(),
            sites: self.delegate.sites.borrow().clone(),
            web_dark: self.delegate.web_dark.get(),
            never_save: self.never_save.clone(),
            ai: self.ai.cfg.clone(),
            ai_perms: self.ai.perms.clone(),
            controls_right: self.chrome.controls == eve_ui::ControlsSide::Right,
            update_check: self.upd.check,
            update_last: self.upd.last,
            update_skip: self.upd.skip.clone(),
            window_wallpaper: self.window_wallpaper,
        }
    }

    /// 바뀐 것만 저장한다
    fn save(&mut self) {
        let Some(dir) = self.dir.clone() else { return };
        let text = self.settings().to_text();
        if text != self.saved {
            match settings::write(&dir, "settings.txt", &text) {
                Ok(()) => self.saved = text,
                Err(e) => eprintln!("설정을 저장하지 못했습니다 ({}): {e}", dir.display()),
            }
        }
        if self.history_dirty {
            if let Err(e) = settings::write(&dir, "history.tsv", &settings::history_text(&self.history)) {
                eprintln!("기록을 저장하지 못했습니다: {e}");
            }
            self.history_dirty = false;
        }
    }

    /// 탭을 바꾼다. 잠든 탭이면 깨운다. 떠나는 탭은 마지막 화면을 썸네일로 남긴다.
    /// 보이기·숨기기는 그릴 때 `sync_visibility`가 맞춘다.
    fn activate(&mut self, index: usize) {
        if self.tabs.is_empty() {
            return;
        }
        let index = index.min(self.tabs.len() - 1);
        if index != self.active {
            self.capture_thumb(self.active);
            if let Some(w) = self.tabs.get(self.active).and_then(|t| t.wv.as_ref()) {
                w.set_focused(false);
            }
        }
        self.active = index;
        // 타일이면 타일의 탭을 모두 깨운다
        let mut wake: Vec<TabId> = vec![self.tabs[index].id];
        if self.tiles.contains(&self.tabs[index].id) {
            wake.extend(self.tiles.iter().copied());
        }
        for id in wake {
            if let Some(i) = self.index_of(id)
                && self.tabs[i].is_asleep()
            {
                self.wake(i);
            }
        }
        if let Some(w) = &self.tabs[index].wv {
            w.set_focused(!self.chrome.address_open() && self.peek.is_none());
        }
        self.focus_life();
        self.window.request_redraw();
    }

    /// 잠든 탭을 깨운다: 다시 불러오고, 다 불러올 때까지 썸네일을 덮어 보여 준다
    fn wake(&mut self, i: usize) {
        let id = self.tabs[i].id;
        // 타일의 다른 탭이 이미 공용 영역을 쓰고 있으면 따로 그려야 한다
        let shared_taken = self.tiles.contains(&id)
            && self.tiles.iter().filter(|t| **t != id).any(|t| {
                self.index_of(*t)
                    .and_then(|k| self.tabs[k].wv.as_ref())
                    .is_some_and(|w| !self.ctx_of.contains_key(&w.id()))
            });
        let url = Url::parse(&self.tabs[i].url_or_blank()).unwrap_or_else(|_| Url::parse("about:blank").expect("고정"));
        let wv = if shared_taken { self.build_own(url) } else { self.build_webview(url) };
        let t = &mut self.tabs[i];
        t.waking = t.thumb.is_some() || t.scroll != (0, 0);
        t.wv = Some(wv);
    }

    /// 탭을 재운다: 웹뷰를 내리고 주소·제목·썸네일·스크롤 위치만 남긴다. 지금 보이는 탭은 재우지 않는다
    fn sleep_tab(&mut self, id: TabId) -> bool {
        if self.visible_ids().contains(&id) && self.index_of(id).is_some() {
            return false;
        }
        let Some(t) = self.tab_mut(id) else { return false };
        let Some(wv) = t.wv.take() else { return false };
        t.refresh_from(&wv);
        t.scroll = t.guard.scroll;
        t.waking = false;
        t.thumb_tex = None;
        let wid = wv.id();
        if self.shown.remove(&wid) {
            wv.hide();
        }
        self.forget(wid);
        self.life.set_state(id, TabState::Asleep);
        // 웹뷰를 놓으면 Servo가 페이지를 닫는다. 그 사이트의 다른 페이지가 없으면 콘텐츠 프로세스도 끝난다
        drop(wv);
        self.trim_at = Some(Instant::now() + Duration::from_secs(3));
        true
    }

    /// 오래 잠든 탭을 보관함으로 (탭 목록에서 뺀다)
    fn archive_tab(&mut self, id: TabId) {
        let at = unix_now();
        let push = |archive: &mut Vec<SavedTab>, t: &Tab| {
            if !t.is_blank() {
                archive.push(SavedTab { url: t.url.clone(), title: t.title.clone(), at });
                if archive.len() > ARCHIVE_MAX {
                    archive.remove(0);
                }
            }
        };
        if let Some(i) = self.index_of(id) {
            if i == self.active || self.tabs.len() <= 1 {
                return;
            }
            let t = self.tabs.remove(i);
            if i < self.active {
                self.active -= 1;
            }
            push(&mut self.spaces[self.cur_space].archive, &t);
            self.tiles.retain(|x| *x != id);
            if self.tiles.len() < 2 {
                self.tiles.clear();
            }
            if let Some(w) = t.wv {
                self.forget(w.id());
            }
        } else {
            for sp in &mut self.spaces {
                if let Some(i) = sp.tabs.iter().position(|t| t.id == id) {
                    if sp.tabs.len() <= 1 {
                        return;
                    }
                    let t = sp.tabs.remove(i);
                    if i < sp.active || sp.active >= sp.tabs.len() {
                        sp.active = sp.active.saturating_sub(1);
                    }
                    sp.tiles.retain(|x| *x != id);
                    push(&mut sp.archive, &t);
                    if let Some(w) = t.wv {
                        self.ctx_of.remove(&w.id());
                        self.shown.remove(&w.id());
                    }
                    break;
                }
            }
        }
        self.life.close(id);
    }

    /// 떠나는 탭의 마지막 화면을 작은 JPEG로 남긴다 (숨긴 웹뷰는 다시 그려지지 않으므로 지금 찍어 둔다)
    fn capture_thumb(&mut self, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        let Some(wv) = &t.wv else { return };
        if t.is_blank() || t.waking || !self.shown.contains(&wv.id()) {
            return;
        }
        let ctx = self.ctx(wv);
        let size = ctx.size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let _ = ctx.make_current();
        let rect = DeviceIntRect::from_size(DeviceIntSize::new(size.width as i32, size.height as i32));
        if let Some(img) = ctx.read_to_image(rect)
            && let Some(jpg) = tabs::encode_thumb(&img)
        {
            let t = &mut self.tabs[i];
            t.thumb = Some(jpg);
            t.thumb_tex = None;
        }
    }

    /// 수명 주기가 정한 상태 변화를 실제 웹뷰에 적용한다
    fn apply_transitions(&mut self, list: Vec<Transition>) {
        let mut slept = 0;
        for t in list {
            match t.to {
                TabState::Asleep => {
                    if self.sleep_tab(t.id) {
                        slept += 1;
                    } else {
                        self.life.set_state(t.id, t.from);
                    }
                }
                TabState::Archived => self.archive_tab(t.id),
                // 동결: Servo에 해당 기능이 없어 아직 아무것도 하지 않는다
                _ => {}
            }
        }
        if slept > 0 {
            self.window.request_redraw();
        }
    }

    /// 몇 초마다: 보호 조건 반영, 수명 주기, 예산, 메모리 보고서
    /// 페이지가 보낸 로그인 신호 처리
    fn absorb_logins(&mut self) {
        let signals: Vec<(WebViewId, String, LoginSignal)> = self.delegate.logins.borrow_mut().drain(..).collect();
        for (id, url, sig) in signals {
            match sig {
                LoginSignal::Field(kind, rect) => {
                    if kind == FieldKind::NewPassword && self.generated_pw.is_none() {
                        self.generated_pw = Some(eve_vault::generate_password(16));
                    }
                    self.field_hint = Some((id, url, kind, rect));
                }
                LoginSignal::FieldBlur => {
                    if self.field_hint.as_ref().is_some_and(|(w, ..)| *w == id) {
                        self.field_hint = None;
                    }
                }
                LoginSignal::HasForm => {
                    self.login_pages.insert(id, url);
                }
                LoginSignal::Submitted(user, pass) => {
                    let Some(origin) = eve_vault::origin_of(&url) else { continue };
                    let Some(v) = &self.vault else { continue };
                    if v.has(&origin, &user, &pass)
                        || self.login_declined.contains(&(origin.clone(), user.clone()))
                        || self.never_save.contains(&origin)
                    {
                        continue;
                    }
                    self.pending_login = Some((origin, user, pass));
                }
            }
        }
    }

    fn timers(&mut self) {
        let now = Instant::now();
        if let Some(rx) = &self.shield_update
            && let Ok(result) = rx.try_recv()
        {
            self.shield_update = None;
            match result {
                Ok(n) => {
                    // 새 엔진으로 바꾸되 켬/끔과 허용 사이트는 그대로
                    let mut fresh = eve_shield::load(self.dir.as_deref());
                    let old = self.delegate.shield.borrow();
                    fresh.enabled = old.enabled;
                    for h in old.allowed_sites() {
                        fresh.set_allowed(h, true);
                    }
                    drop(old);
                    *self.delegate.shield.borrow_mut() = fresh;
                    eprintln!("광고 차단 목록 {n}개를 새로 받았습니다");
                }
                Err(e) => eprintln!("광고 차단 목록을 받지 못했습니다 (다음 실행 때 다시): {e}"),
            }
        }
        // 할당기가 쥔 빈 메모리를 OS에 돌려주기 (탭을 재우고 3초 뒤)
        if self.trim_at.is_some_and(|t| now >= t) {
            self.trim_at = None;
            eve_memory::release_free_memory();
        }
        if now.duration_since(self.last_probe) >= PROBE_EVERY {
            self.last_probe = now;
            self.probe_pages();
        }
        if self.show_memory && now.duration_since(self.last_report) >= REPORT_EVERY && self.report.is_none() {
            self.last_report = now;
            self.report = Some(servo_backend::request_memory_report(&self.servo));
        }
        if let Some(slot) = &self.report
            && let Some(entries) = slot.lock().ok().and_then(|mut g| g.take())
        {
            self.tab_mem = eve_engine::by_url(&entries).into_iter().collect();
            self.report = None;
        }
        if now.duration_since(self.last_tick) < TICK {
            return;
        }
        self.last_tick = now;
        let probes: Vec<(TabId, Probe)> = self.probes.borrow().iter().map(|(k, v)| (*k, *v)).collect();
        for (id, p) in probes {
            if let Some(t) = self.tab_mut(id) {
                t.guard = p;
            }
            self.life.set_guards(id, Guards { playing_audio: p.audio, form_dirty: p.form, ..Guards::default() });
        }
        let ticked = self.life.tick(self.now());
        self.apply_transitions(ticked);
        if let Ok(tree) = eve_memory::measure_tree(std::process::id()) {
            self.mem_total = tree.total_private();
            if self.mem_total > self.budget {
                for t in self.life.tabs().to_vec() {
                    let bytes = self.tab_url(t.id).and_then(|u| self.tab_mem.get(&u).copied()).unwrap_or(0);
                    self.life.set_memory(t.id, bytes);
                }
                let reclaimed = self.life.reclaim(self.mem_total, self.budget);
                self.apply_transitions(reclaimed);
            }
        }
    }

    fn tab_url(&self, id: TabId) -> Option<String> {
        self.tabs
            .iter()
            .chain(self.spaces.iter().flat_map(|s| s.tabs.iter()))
            .find(|t| t.id == id)
            .map(|t| t.url.clone())
    }

    /// 깨어 있는 페이지에 소리 재생·입력 중인지와 스크롤 위치를 물어본다 (답은 나중에 온다)
    fn probe_pages(&self) {
        let all = self.tabs.iter().chain(self.spaces.iter().flat_map(|s| s.tabs.iter()));
        for t in all {
            let Some(wv) = &t.wv else { continue };
            if t.is_blank() {
                continue;
            }
            let (id, probes) = (t.id, self.probes.clone());
            wv.evaluate_javascript(tabs::PROBE_JS, move |r| {
                if let Ok(JSValue::String(s)) = r
                    && let Some(p) = tabs::parse_probe(&s)
                {
                    probes.borrow_mut().insert(id, p);
                }
            });
        }
    }

    /// 이번 프레임에 보이는 웹뷰만 `show`, 나머지는 `hide` (바뀐 것만)
    fn sync_visibility(&mut self, visible: &[WebViewId]) {
        let all = self.tabs.iter().filter_map(|t| t.wv.as_ref()).chain(self.peek.iter());
        for w in all {
            let id = w.id();
            let want = visible.contains(&id);
            if want && self.shown.insert(id) {
                w.show();
            } else if !want && self.shown.remove(&id) {
                w.hide();
            }
        }
    }

    fn close_tab(&mut self, index: usize) -> Flow {
        if index >= self.tabs.len() {
            return Flow::Continue;
        }
        let gone = self.tabs.remove(index);
        self.life.close(gone.id);
        self.tiles.retain(|x| *x != gone.id);
        if self.tiles.len() < 2 {
            self.tiles.clear();
        }
        if let Some(w) = &gone.wv {
            self.forget(w.id());
        }
        drop(gone);
        if self.tabs.is_empty() {
            if self.spaces.len() == 1 {
                return Flow::Exit;
            }
            // 공간이 여럿이면 창을 닫지 않고 빈 탭을 연다
            self.active = 0;
            self.new_tab(Url::parse("about:blank").expect("고정 주소"));
            self.open_address();
            return Flow::Continue;
        }
        let next = if index < self.active || self.active >= self.tabs.len() {
            self.active.saturating_sub(1)
        } else {
            self.active
        };
        // 지운 탭이 보던 탭이었다면 새 탭을 보여 준다
        self.active = usize::MAX;
        self.activate(next.min(self.tabs.len() - 1));
        Flow::Continue
    }

    fn page_has_keyboard(&self) -> bool {
        !self.egui.egui_ctx.memory(|m| m.focused().is_some()) && !self.chrome.address_open()
    }

    /// 포인터 아래의 웹 페이지와 그 자리 (팔레트·떠 있는 UI 위면 없음)
    fn page_at(&self, p: PhysicalPosition<f64>) -> Option<(WebView, egui::Rect)> {
        let s = self.scale();
        let q = egui::pos2(p.x as f32 / s, p.y as f32 / s);
        if self.chrome.address_open() || (self.peek.is_none() && self.covers.iter().any(|c| c.contains(q))) {
            return None;
        }
        self.hits.iter().find(|(r, _)| r.contains(q)).map(|(r, w)| (w.clone(), *r))
    }

    fn in_content(&self, p: PhysicalPosition<f64>) -> bool {
        self.page_at(p).is_some()
    }

    fn to_page_point(&self, p: PhysicalPosition<f64>, rect: egui::Rect) -> DevicePoint {
        let s = self.scale();
        DevicePoint::new(p.x as f32 - rect.min.x * s, p.y as f32 - rect.min.y * s)
    }

    /// 키보드가 갈 웹뷰: Peek가 열려 있으면 Peek
    fn key_target(&self) -> Option<WebView> {
        self.peek.clone().or_else(|| self.active_webview())
    }

    fn on_window_event(&mut self, event: WindowEvent) -> Flow {
        self.servo.spin_event_loop();
        let egui_resp = self.egui.on_window_event(&self.window, &event);
        // egui는 그리기 이벤트에도 "다시 그려야 함"이라고 답한다. 그대로 따르면 쉬지 않고 다시 그리게 된다
        // (1단계부터 있던 버그: 가만히 있어도 초당 약 90번 그렸다). 애니메이션은 egui의 예약이 맡는다
        if egui_resp.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            self.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => return Flow::Exit,
            WindowEvent::RedrawRequested => return self.redraw(),
            // 창 유리: 창을 옮기면 카드 안에 비치는 바탕화면 자리도 바뀐다
            WindowEvent::Moved(_) if self.chrome.glass && self.desk.is_some() => self.window.request_redraw(),
            WindowEvent::Resized(size) => {
                self.window_ctx.resize(size);
                self.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                for wv in self.tabs.iter().filter_map(|t| t.wv.as_ref()).chain(self.peek.iter()) {
                    wv.set_hidpi_scale_factor(Scale::new(scale_factor as f32));
                }
                self.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
                self.delegate.shift.set(m.state().shift_key());
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = position;
                self.update_resize_edge();
                if self.resize_dir.is_none()
                    && let Some((wv, rect)) = self.page_at(position)
                {
                    wv.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(
                        self.to_page_point(position, rect).into(),
                    )));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Pressed
                    && button == winit::event::MouseButton::Left
                    && let Some(dir) = self.resize_dir
                {
                    let _ = self.window.drag_resize_window(dir);
                    return Flow::Continue;
                }
                if let Some((wv, rect)) = self.page_at(self.cursor_pos) {
                    if state == ElementState::Pressed {
                        // 페이지를 누르면 키보드도 페이지로 간다. 타일이면 그 칸이 포커스
                        self.egui.egui_ctx.memory_mut(|m| {
                            if let Some(id) = m.focused() {
                                m.surrender_focus(id);
                            }
                        });
                        if let Some(i) = self.tabs.iter().position(|t| t.wv.as_ref().is_some_and(|w| w.id() == wv.id()))
                            && i != self.active
                        {
                            self.activate(i);
                        }
                        wv.set_focused(true);
                    }
                    let Some(button) = map_mouse_button(button) else { return Flow::Continue };
                    let action =
                        if state == ElementState::Pressed { MouseButtonAction::Down } else { MouseButtonAction::Up };
                    let point = self.to_page_point(self.cursor_pos, rect);
                    wv.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(action, button, point.into())));
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some((wv, rect)) = self.page_at(self.cursor_pos) {
                    let (x, y, mode) = match delta {
                        MouseScrollDelta::LineDelta(dx, dy) => {
                            ((dx * 76.0) as f64, (dy * 76.0) as f64, WheelMode::DeltaLine)
                        }
                        MouseScrollDelta::PixelDelta(d) => (d.x, d.y, WheelMode::DeltaPixel),
                    };
                    let point = self.to_page_point(self.cursor_pos, rect);
                    wv.notify_input_event(InputEvent::Wheel(WheelEvent::new(
                        WheelDelta { x, y, z: 0.0, mode },
                        point.into(),
                    )));
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed
                    && let Some(flow) = self.shortcut(&event)
                {
                    return flow;
                }
                if self.page_has_keyboard()
                    && let Some(wv) = self.key_target()
                {
                    wv.notify_input_event(InputEvent::Keyboard(keyboard_event_from_winit(&event, self.modifiers)));
                }
            }
            WindowEvent::Ime(ime) => {
                if self.page_has_keyboard()
                    && let Some(wv) = self.key_target()
                {
                    let send = |state, data: String| {
                        wv.notify_input_event(InputEvent::Ime(ImeEvent::Composition(CompositionEvent { state, data })));
                    };
                    match ime {
                        Ime::Enabled => send(CompositionState::Start, String::new()),
                        Ime::Preedit(text, _) => send(CompositionState::Update, text),
                        Ime::Commit(text) => {
                            send(CompositionState::Update, text.clone());
                            send(CompositionState::End, text);
                        }
                        Ime::Disabled => {}
                    }
                }
            }
            _ => {}
        }
        Flow::Continue
    }

    /// 단축키. 한글 자판에서도 동작하도록 글자가 아니라 키 위치로 판별한다.
    fn shortcut(&mut self, event: &winit::event::KeyEvent) -> Option<Flow> {
        let PhysicalKey::Code(code) = event.physical_key else { return None };
        let m = self.modifiers;
        let cmd = if cfg!(target_os = "macos") { m.super_key() } else { m.control_key() };
        let back_fwd_mod = if cfg!(target_os = "macos") { m.super_key() } else { m.alt_key() };
        let wv = self.active_webview();
        match code {
            KeyCode::Escape if self.peek.is_some() && !self.chrome.address_open() => self.close_peek(),
            KeyCode::KeyD if cmd && !m.shift_key() => {
                let _ = self.command(Command::AddFavorite(None));
            }
            KeyCode::KeyT if cmd => {
                self.new_tab(Url::parse("about:blank").expect("고정 주소"));
                self.open_address();
            }
            KeyCode::KeyW if cmd => return Some(self.close_tab(self.active)),
            KeyCode::KeyL if cmd && !m.shift_key() => self.open_address(),
            KeyCode::KeyK if cmd => {
                self.chrome.open_palette();
                if let Some(wv) = &wv {
                    wv.set_focused(false);
                }
            }
            KeyCode::KeyF if cmd && m.shift_key() => self.chrome.focus = !self.chrome.focus,
            KeyCode::KeyL if cmd && m.shift_key() => {
                let _ = self.command(Command::FillLogin(0));
            }
            KeyCode::KeyD if cmd && m.shift_key() => {
                let _ = self.command(Command::ToggleWebDark);
            }
            KeyCode::KeyJ if cmd => {
                let _ = self.command(Command::ToggleAiPanel);
            }
            KeyCode::KeyR if cmd => wv?.reload(),
            KeyCode::F5 => wv?.reload(),
            KeyCode::Tab if m.control_key() => {
                let n = self.tabs.len();
                let next = if m.shift_key() { (self.active + n - 1) % n } else { (self.active + 1) % n };
                self.activate(next);
            }
            KeyCode::Backslash if cmd => self.chrome.sidebar_expanded = !self.chrome.sidebar_expanded,
            KeyCode::ArrowLeft if back_fwd_mod && self.page_has_keyboard() => {
                wv?.go_back(1);
            }
            KeyCode::ArrowRight if back_fwd_mod && self.page_has_keyboard() => {
                wv?.go_forward(1);
            }
            KeyCode::BracketLeft if cfg!(target_os = "macos") && m.super_key() => {
                wv?.go_back(1);
            }
            KeyCode::BracketRight if cfg!(target_os = "macos") && m.super_key() => {
                wv?.go_forward(1);
            }
            KeyCode::Digit1
            | KeyCode::Digit2
            | KeyCode::Digit3
            | KeyCode::Digit4
            | KeyCode::Digit5
            | KeyCode::Digit6
            | KeyCode::Digit7
            | KeyCode::Digit8
            | KeyCode::Digit9
                if cmd =>
            {
                let n = code as usize - KeyCode::Digit1 as usize;
                // 9는 마지막 탭
                let i = if code == KeyCode::Digit9 { self.tabs.len() - 1 } else { n.min(self.tabs.len() - 1) };
                self.activate(i);
            }
            _ => return None,
        }
        self.window.request_redraw();
        Some(Flow::Continue)
    }

    fn open_address(&mut self) {
        let url = self.tabs.get(self.active).map(|t| t.url.clone()).unwrap_or_default();
        self.chrome.open_address(&url);
        if let Some(wv) = self.active_webview() {
            wv.set_focused(false);
        }
        self.window.request_redraw();
    }

    /// 테두리 없는 창: 가장자리 6px에서 크기 조절
    fn update_resize_edge(&mut self) {
        let size = self.window.inner_size();
        let (x, y, w, h) = (self.cursor_pos.x, self.cursor_pos.y, size.width as f64, size.height as f64);
        let e = 6.0 * self.window.scale_factor();
        let dir = if self.window.is_maximized() {
            None
        } else {
            match (x < e, x > w - e, y < e, y > h - e) {
                (true, _, true, _) => Some(ResizeDirection::NorthWest),
                (_, true, true, _) => Some(ResizeDirection::NorthEast),
                (true, _, _, true) => Some(ResizeDirection::SouthWest),
                (_, true, _, true) => Some(ResizeDirection::SouthEast),
                (true, ..) => Some(ResizeDirection::West),
                (_, true, ..) => Some(ResizeDirection::East),
                (_, _, true, _) => Some(ResizeDirection::North),
                (.., true) => Some(ResizeDirection::South),
                _ => None,
            }
        };
        if dir != self.resize_dir {
            self.resize_dir = dir;
            self.window.set_cursor(match dir {
                Some(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => CursorIcon::NwseResize,
                Some(ResizeDirection::NorthEast | ResizeDirection::SouthWest) => CursorIcon::NeswResize,
                Some(ResizeDirection::West | ResizeDirection::East) => CursorIcon::EwResize,
                Some(ResizeDirection::North | ResizeDirection::South) => CursorIcon::NsResize,
                None => CursorIcon::Default,
            });
        }
    }

    fn absorb_servo_requests(&mut self) {
        let created: Vec<WebView> = self.delegate.created.borrow_mut().drain(..).collect();
        for wv in created {
            wv.hide();
            let id = self.alloc_id();
            let now = self.now();
            self.life.open(id, now);
            self.tabs.push(Tab::awake(id, wv));
            self.activate(self.tabs.len() - 1);
        }
        let closed: Vec<WebViewId> = self.delegate.closed.borrow_mut().drain(..).collect();
        for id in closed {
            if self.peek.as_ref().is_some_and(|p| p.id() == id) {
                self.close_peek();
            } else if let Some(i) = self.tabs.iter().position(|t| t.wv.as_ref().is_some_and(|w| w.id() == id)) {
                let _ = self.close_tab(i);
            }
        }
        let peeks: Vec<Url> = self.delegate.peek_requests.borrow_mut().drain(..).collect();
        if let Some(url) = peeks.into_iter().last() {
            self.open_peek(url);
        }
    }

    fn lamp_of(&self, i: usize) -> Lamp {
        let t = &self.tabs[i];
        if i == self.active {
            Lamp::Active
        } else if t.is_asleep() {
            Lamp::Asleep
        } else if self.life.get(t.id).is_some_and(|l| l.state == TabState::Frozen) {
            Lamp::Frozen
        } else {
            Lamp::Background
        }
    }

    fn redraw(&mut self) -> Flow {
        // 이번에 그리므로 예약을 지운다 (그리는 동안 egui가 필요하면 다시 예약한다)
        *self.repaint_at.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.servo.spin_event_loop();
        self.absorb_servo_requests();
        if self.tabs.is_empty() {
            return Flow::Exit;
        }
        if self.tabs[self.active].is_asleep() {
            self.activate(self.active);
        }
        let Some(webview) = self.active_webview() else { return Flow::Exit };
        let visited: Vec<(String, String)> = self.delegate.visited.borrow_mut().drain(..).collect();
        for (url, title) in visited {
            settings::remember(&mut self.history, &url, &title);
            self.history_dirty = true;
        }
        for t in &mut self.tabs {
            t.refresh();
            // 다 불러왔으면 스크롤을 되돌리고 썸네일 덮개를 걷는다
            if t.waking
                && let Some(w) = &t.wv
                && w.load_status() == LoadStatus::Complete
            {
                if t.scroll != (0, 0) {
                    w.evaluate_javascript(tabs::scroll_js(t.scroll), |_| {});
                }
                t.waking = false;
                t.thumb_tex = None;
            }
        }
        self.timers();
        self.absorb_logins();
        self.ai_tick();
        if self.update_tick() == Flow::Exit {
            return Flow::Exit;
        }
        self.poll_desktop();
        // 몇 초마다 점검할 수 있게 깨워 둔다
        self.egui.egui_ctx.request_repaint_after(TICK);

        let tabs: Vec<TabView> = (0..self.tabs.len())
            .map(|i| {
                let t = &self.tabs[i];
                TabView {
                    title: t.title.clone(),
                    url: t.url.clone(),
                    loading: t.wv.as_ref().is_some_and(|w| w.load_status() != LoadStatus::Complete),
                    lamp: self.lamp_of(i),
                    memory: if self.show_memory && !t.is_asleep() { self.tab_mem.get(&t.url).copied() } else { None },
                }
            })
            .collect();
        let url = tabs[self.active].url.clone();
        let title = format!("{} — Eve", tabs[self.active].label());
        if title != self.title {
            self.window.set_title(&title);
            self.title = title;
        }
        self.chrome.maximized = self.window.is_maximized();

        let scale = self.scale();
        let space_names: Vec<String> = self.spaces.iter().map(|s| s.name.clone()).collect();
        let status = self.delegate.status.borrow().clone();
        let active_id = self.tabs[self.active].id;
        let tile_wvs: Vec<WebView> =
            self.tiles.iter().filter_map(|id| self.index_of(*id)).filter_map(|i| self.tabs[i].wv.clone()).collect();
        let view = if self.tiles.len() >= 2 && self.tiles.contains(&active_id) && tile_wvs.len() == self.tiles.len() {
            let k = tile_wvs.iter().position(|w| w.id() == webview.id()).unwrap_or(0);
            View::Tiles(tile_wvs, k)
        } else if self.tabs[self.active].is_blank() {
            View::Dashboard
        } else {
            // 깨우는 중이면 썸네일을 덮는다 (텍스처는 처음 한 번만 만든다)
            let t = &mut self.tabs[self.active];
            if t.waking
                && t.thumb_tex.is_none()
                && let Some(img) = t.thumb.as_deref().and_then(tabs::decode_thumb)
            {
                t.thumb_tex = Some(self.egui.egui_ctx.load_texture("eve-thumb", img, egui::TextureOptions::LINEAR));
            }
            View::Single(webview.clone(), if t.waking { t.thumb_tex.clone() } else { None })
        };
        let mut visible: Vec<WebViewId> = match &view {
            View::Dashboard => Vec::new(),
            View::Single(w, _) => vec![w.id()],
            View::Tiles(ws, _) => ws.iter().map(|w| w.id()).collect(),
        };
        visible.extend(self.peek.iter().map(|p| p.id()));
        self.sync_visibility(&visible);
        let ctxs: HashMap<WebViewId, Rc<OffscreenRenderingContext>> = match &view {
            View::Dashboard => HashMap::new(),
            View::Single(w, _) => [(w.id(), self.ctx(w))].into(),
            View::Tiles(ws, _) => ws.iter().map(|w| (w.id(), self.ctx(w))).collect(),
        };
        let peek = self.peek.clone().map(|p| {
            let ctx = self.ctx(&p);
            let title = p.page_title().unwrap_or_default();
            let url = p.url().map(|u| u.to_string()).unwrap_or_default();
            (p, ctx, title, url)
        });
        let theme = self.spaces[self.cur_space].theme.clone();
        let archived: Vec<HistoryView> = self.spaces[self.cur_space]
            .archive
            .iter()
            .map(|a| HistoryView { title: a.title.clone(), url: a.url.clone() })
            .collect();
        let memory = self.show_memory.then_some(MemoryView {
            total: self.mem_total,
            budget: self.budget,
            sleep_after_min: self.sleep_after_min,
            archived: archived.len(),
        });
        let now = local_time();
        let recent: Vec<HistoryView> = self.history.iter().take(12).cloned().collect();
        let (site, fill_users, passwords) = self.site_info(&webview, &url);
        let login_menu = self.login_menu(&webview, &url);
        let save_login = self.pending_login.as_ref().map(|(origin, user, _)| SaveLogin {
            origin: origin.clone(),
            username: user.clone(),
            update: self.vault.as_ref().is_some_and(|v| v.find(origin).iter().any(|e| &e.username == user)),
        });
        let ext_views = self.ext_views();
        let perm_rows = self.perm_rows();
        let ai_base = self.chrome.ai.open.then(|| self.ai_view_base());
        let ai_view = ai_base.map(|mut v| {
            v.items = &self.ai.items;
            v.extensions = &ext_views;
            v.perms = &perm_rows;
            v.blocked_sites = &self.ai.perms.blocked_sites;
            v.draft = self.ai.draft.as_ref().map(|(_, d)| d);
            v.ext_error = self.ai.ext_error.as_deref();
            v
        });
        let window_wallpaper = self.window_wallpaper;
        let see_through = self.chrome.glass && self.glass_ok;
        // 창 유리: 페이지 모서리를 투명하게 깎을 반지름
        let corner = see_through.then_some(eve_ui::tokens::layout::PAGE_RADIUS);
        let frame = Frame {
            see_through,
            desk: if see_through { self.desk.as_ref() } else { None },
            info: self.upd.card.clone(),
            window_wallpaper,
            ai: ai_view,
            tabs: &tabs,
            active: self.active,
            can_go_back: webview.can_go_back(),
            can_go_forward: webview.can_go_forward(),
            loading: tabs[self.active].loading,
            url: &url,
            history: &self.history,
            spaces: &space_names,
            active_space: self.cur_space,
            theme: &theme,
            backdrop: self.backdrop.as_ref(),
            status: if self.peek.is_some() { None } else { status.as_deref() },
            tiled: matches!(view, View::Tiles(..)),
            memory,
            archived: &archived,
            site,
            save_login,
            fill_users: &fill_users,
            login_menu,
            passwords: &passwords,
        };
        let (egui, palette, chrome) = (&mut self.egui, &self.palette, &mut self.chrome);
        let (dash_ui, dash, ratio) = (&mut self.dash_ui, &mut self.spaces[self.cur_space].dash, &mut self.ratio);
        let mut actions = Vec::new();
        let mut content = egui::Rect::NOTHING;
        let mut covers = Vec::new();
        let mut hits: Vec<(egui::Rect, WebView)> = Vec::new();
        let mut pane_actions = Vec::new();
        let mut peek_out = None;
        egui.run(&self.window, |ui| {
            let mut paint_page = |ui: &mut egui::Ui, lk: &Look, rect: egui::Rect| -> Painted {
                let mut painted = Painted::default();
                match &view {
                    View::Dashboard => {
                        // 창이 단색이면 배경 그림은 새 탭 카드 안에만 깐다
                        if !window_wallpaper && let Some(bd) = lk.backdrop {
                            bd.paint_in(ui.painter(), lk.screen, rect, eve_ui::tokens::layout::PAGE_RADIUS);
                        }
                        let o = dashboard::draw(ui, lk, dash_ui, dash, rect, now, &recent);
                        painted.dock = o.search;
                        painted.open_palette = o.open_palette;
                        if let Some(u) = o.navigate {
                            painted.actions.push(Action::Navigate(u));
                        }
                    }
                    View::Single(w, thumb) => {
                        paint_webview(ui, w, &ctxs[&w.id()], rect, scale, corner);
                        if let Some(tex) = thumb {
                            paint_thumb(ui, tex, rect);
                        }
                        painted.pages.push(rect);
                        hits.push((rect, w.clone()));
                    }
                    View::Tiles(ws, k) => {
                        let panes = panes::layout(rect, ws.len(), *ratio);
                        for (w, r) in ws.iter().zip(&panes) {
                            paint_webview(ui, w, &ctxs[&w.id()], *r, scale, corner);
                            hits.push((*r, w.clone()));
                        }
                        pane_actions = panes::chrome(ui, lk, rect, &panes, *k, ratio);
                        painted.covers = panes::covers(&panes, ui.input(|i| i.pointer.hover_pos()));
                        painted.pages = panes;
                    }
                }
                if let Some((p, ctx, title, url)) = &peek {
                    let o = panes::peek(ui, lk, ui.max_rect(), title, url);
                    paint_webview(ui, p, ctx, o.page, scale, corner);
                    // Peek가 열려 있으면 마우스는 Peek로만
                    hits.clear();
                    hits.push((o.page, p.clone()));
                    peek_out = Some(o);
                }
                painted
            };
            let drawn = eve_ui::chrome::draw(ui, palette, chrome, &frame, &mut paint_page);
            actions = drawn.actions;
            content = drawn.content;
            covers = drawn.covers;
        });
        self.content = content;
        self.covers = covers;
        self.hits = hits;
        for a in pane_actions {
            if let PaneAction::Remove(k) = a
                && k < self.tiles.len()
            {
                self.tiles.remove(k);
                if self.tiles.len() < 2 {
                    self.tiles.clear();
                }
            }
        }
        if let Some(o) = peek_out {
            if o.to_tile {
                self.peek_to_tab(true);
            } else if o.to_tab {
                self.peek_to_tab(false);
            } else if o.close {
                self.close_peek();
            }
        }

        // 페이지 위에서는 페이지가 원하는 커서, 한글 입력도 페이지로
        if self.resize_dir.is_none() && self.in_content(self.cursor_pos) {
            self.window.set_cursor(map_cursor(self.delegate.cursor.get()));
        }
        let page_kb = self.page_has_keyboard();
        if page_kb && !self.ime_for_page {
            self.window.set_ime_allowed(true);
        }
        self.ime_for_page = page_kb;

        for a in actions {
            if self.apply(a) == Flow::Exit {
                return Flow::Exit;
            }
        }
        self.save();

        let _ = self.offscreen.make_current();
        self.window_ctx.prepare_for_rendering();
        if self.chrome.glass && self.glass_ok {
            // 창 유리: 투명하게 지우고 그린다 (칠하지 않은 곳·반투명한 곳으로 바탕화면이 비친다)
            use egui_glow::glow::HasContext;
            let gl = self.egui.painter.gl();
            unsafe {
                gl.clear_color(0.0, 0.0, 0.0, 0.0);
                gl.clear(egui_glow::glow::COLOR_BUFFER_BIT);
            }
        }
        self.egui.paint(&self.window);
        self.window_ctx.present();
        Flow::Continue
    }

    fn apply(&mut self, action: Action) -> Flow {
        let wv = self.active_webview();
        match action {
            Action::Activate(i) => self.activate(i),
            Action::Close(i) => return self.close_tab(i),
            Action::NewTab => {
                self.new_tab(Url::parse("about:blank").expect("고정 주소"));
                self.open_address();
            }
            Action::Back => {
                if let Some(w) = wv {
                    w.go_back(1);
                }
            }
            Action::Forward => {
                if let Some(w) = wv {
                    w.go_forward(1);
                }
            }
            Action::Reload => {
                if let Some(w) = wv {
                    w.reload();
                }
            }
            Action::Navigate(text) => match Url::parse(&resolve_input(&text)) {
                Ok(url) => {
                    if let Some(w) = wv {
                        w.load(url);
                        w.set_focused(true);
                    }
                }
                Err(e) => eprintln!("주소를 열 수 없습니다: {text} ({e})"),
            },
            Action::AddressClosed => {
                if let Some(w) = wv {
                    w.set_focused(true);
                }
            }
            Action::Window(WindowAction::Close) => return Flow::Exit,
            Action::Window(WindowAction::Minimize) => self.window.set_minimized(true),
            Action::Window(WindowAction::ToggleMaximize) => self.window.set_maximized(!self.window.is_maximized()),
            Action::DragWindow => {
                let _ = self.window.drag_window();
            }
            Action::Command(c) => return self.command(c),
        }
        self.window.request_redraw();
        Flow::Continue
    }
}

impl Browser {
    fn command(&mut self, c: Command) -> Flow {
        if self.ai_command(&c) || self.update_command(&c) {
            return Flow::Continue;
        }
        match c {
            Command::CloseTab => return self.close_tab(self.active),
            Command::SetLayout(l) => self.chrome.layout = l,
            Command::ToggleSidebar => self.chrome.sidebar_expanded = !self.chrome.sidebar_expanded,
            Command::ToggleFocus => self.chrome.focus = !self.chrome.focus,
            Command::ToggleGlass => {
                // 유리 효과: 유리 카드 + 창 뒤로 바탕화면 비침(OS 흐림)을 함께 켜고 끈다
                self.chrome.glass = !self.chrome.glass;
                if self.chrome.glass && self.glass_ok && self.desk.is_none() {
                    self.load_desktop();
                }
            }
            Command::Theme(t) => {
                let sp = &mut self.spaces[self.cur_space];
                sp.theme = t;
                sp.file = None;
                self.refresh_look();
            }
            Command::WallpaperFile(path) => {
                let sp = &mut self.spaces[self.cur_space];
                let old = (sp.theme.clone(), sp.file.clone());
                sp.theme = "file".into();
                sp.file = Some(path);
                self.refresh_look();
                // 못 열었으면 원래대로
                let sp = &mut self.spaces[self.cur_space];
                if sp.theme != "file" {
                    (sp.theme, sp.file) = old;
                    self.refresh_look();
                }
            }
            Command::NewSpace => self.new_space(),
            Command::SwitchSpace(i) => self.switch_space(i),
            Command::RenameSpace(name) => self.spaces[self.cur_space].name = name,
            Command::CloseSpace => self.close_space(),
            Command::AddFavorite(url) => {
                let (url, title) = match url {
                    Some(u) => (resolve_input(&u), String::new()),
                    None => match self.tabs.get(self.active) {
                        Some(t) if !t.is_blank() => (t.url.clone(), t.title.clone()),
                        _ => return Flow::Continue,
                    },
                };
                self.spaces[self.cur_space].dash.add_favorite(&url, &title);
            }
            Command::EditDashboard => {
                if !self.tabs.get(self.active).is_some_and(|t| t.is_blank()) {
                    self.new_tab(Url::parse("about:blank").expect("고정 주소"));
                }
                self.chrome.close_address();
                self.dash_ui.edit = true;
            }
            Command::TileWith(i) => self.tile_with(i),
            Command::Untile => self.tiles.clear(),
            Command::Peek(u) => match Url::parse(&resolve_input(&u)) {
                Ok(url) => self.open_peek(url),
                Err(e) => eprintln!("주소를 열 수 없습니다: {u} ({e})"),
            },
            Command::SleepTab(i) => {
                if let Some(id) = self.tabs.get(i).map(|t| t.id) {
                    self.sleep_tab(id);
                }
            }
            Command::SleepUnused => {
                let list = self.life.sleep_all_unused();
                self.apply_transitions(list);
            }
            Command::SetSleepAfter(m) => {
                self.sleep_after_min = m;
                self.life.policy = policy(self.sleep_after_min, self.archive_after_h);
            }
            Command::ToggleMemory => {
                self.show_memory = !self.show_memory;
                if !self.show_memory {
                    self.chrome.memory_panel = false;
                }
            }
            Command::ToggleMemoryPanel => {
                self.show_memory = true;
                self.chrome.memory_panel = !self.chrome.memory_panel;
            }
            Command::ShowArchive => {
                self.chrome.memory_panel = false;
                self.chrome.open_palette_with("보관함 ");
            }
            Command::RestoreArchived(i) => {
                let archive = &mut self.spaces[self.cur_space].archive;
                if i < archive.len() {
                    let a = archive.remove(i);
                    match Url::parse(&a.url) {
                        Ok(u) => self.new_tab(u),
                        Err(e) => eprintln!("보관함의 주소를 열 수 없습니다: {} ({e})", a.url),
                    }
                }
            }
            Command::ClearArchive => self.spaces[self.cur_space].archive.clear(),
            Command::ToggleShield => {
                let on = {
                    let mut sh = self.delegate.shield.borrow_mut();
                    sh.enabled = !sh.enabled;
                    sh.enabled
                };
                eprintln!("광고 차단 {}", if on { "켬" } else { "끔" });
                self.reload_active();
            }
            Command::ToggleShieldSite => {
                let host = self.active_host();
                if !host.is_empty() {
                    let mut sh = self.delegate.shield.borrow_mut();
                    let allowed = sh.allowed_sites().any(|h| *h == host);
                    sh.set_allowed(&host, !allowed);
                    drop(sh);
                    self.reload_active();
                }
            }
            Command::ToggleSiteDark => {
                // 지금 보이는 것과 반대로. 전체 설정과 같아지면 예외를 지운다
                let global = self.delegate.web_dark.get();
                let now = sitejs::dark_for(global, self.delegate.sites.borrow().get(&self.active_host()));
                let want = !now;
                self.edit_site(move |c| c.dark = if want == global { None } else { Some(want) });
                if let Some(w) = self.active_webview() {
                    self.delegate.apply_dark(&w);
                }
            }
            Command::ToggleSiteUnlock => {
                // 끌 때는 이미 붙인 처리기를 뗄 수 없어 다시 불러온다
                let was_on = self.delegate.sites.borrow().get(&self.active_host()).is_some_and(|c| c.unlock);
                self.edit_site(|c| c.unlock = !c.unlock);
                if was_on {
                    self.reload_active();
                }
            }
            Command::SetSiteCss(css) => self.edit_site(move |c| c.css = css),
            Command::ToggleSitePanel => self.chrome.site_panel = !self.chrome.site_panel,
            Command::ToggleWebDark => {
                self.delegate.web_dark.set(!self.delegate.web_dark.get());
                self.apply_dark_all();
            }
            Command::SaveLogin => {
                if let (Some((origin, user, pass)), Some(v)) = (self.pending_login.take(), self.vault.as_mut())
                    && let Err(e) = v.save(&origin, &user, &pass)
                {
                    eprintln!("비밀번호를 저장하지 못했습니다: {e}");
                }
            }
            Command::DismissLogin => {
                if let Some((origin, user, _)) = self.pending_login.take() {
                    self.login_declined.insert((origin, user));
                }
            }
            Command::FillLogin(i) => {
                self.fill_login(i);
                self.field_hint = None;
            }
            Command::UseGeneratedPassword => {
                if let (Some(pw), Some(w)) = (self.generated_pw.take(), self.active_webview()) {
                    w.evaluate_javascript(sitejs::fill_new_password_js(&pw), |_| {});
                }
                self.field_hint = None;
            }
            // AI·확장 명령은 위의 `ai_command`가 이미 처리했다
            Command::ToggleAiPanel
            | Command::AiAsk(_)
            | Command::AiStop
            | Command::AiConfirm(_)
            | Command::AiSetPerm { .. }
            | Command::AiBlockSite(_)
            | Command::AiUnblockSite(_)
            | Command::AiToggleMask
            | Command::AiShowPermissions
            | Command::AiNewChat
            | Command::AiSetup(_)
            | Command::AiMakeExtension(_)
            | Command::ExtInstall { .. }
            | Command::ExtDiscard
            | Command::ExtRetry
            | Command::ExtToggle(_)
            | Command::ExtDelete(_)
            | Command::ShowExtensions => {}
            Command::ToggleWindowWallpaper => self.window_wallpaper = !self.window_wallpaper,
            // 업데이트·정보 명령은 위의 `update_command`가 이미 처리했다
            Command::UpdateCheckNow
            | Command::UpdateInstall
            | Command::UpdateNotes
            | Command::UpdateSkip
            | Command::InfoClose
            | Command::ToggleUpdateCheck
            | Command::ShowAbout
            | Command::OpenUrl(_) => {}
            Command::ToggleControlsSide => {
                self.chrome.controls = match self.chrome.controls {
                    eve_ui::ControlsSide::Left => eve_ui::ControlsSide::Right,
                    eve_ui::ControlsSide::Right => eve_ui::ControlsSide::Left,
                }
            }
            Command::NeverSaveSite => {
                if let Some((origin, ..)) = self.pending_login.take()
                    && !self.never_save.contains(&origin)
                {
                    self.never_save.push(origin);
                }
            }
            Command::ShowPasswords => {
                self.chrome.site_panel = false;
                self.chrome.open_palette_with("비밀번호 ");
            }
            Command::CopyPassword(i) => {
                if let Some(e) = self.vault.as_ref().and_then(|v| v.entries().get(i)) {
                    self.egui.egui_ctx.copy_text(e.password.clone());
                }
            }
            Command::DeletePassword(i) => {
                if let Some(v) = self.vault.as_mut()
                    && let Err(e) = v.remove(i)
                {
                    eprintln!("비밀번호를 지우지 못했습니다: {e}");
                }
            }
        }
        self.window.request_redraw();
        Flow::Continue
    }
}

impl Browser {
    fn open_peek(&mut self, url: Url) {
        *self.delegate.status.borrow_mut() = None;
        if let Some(p) = &self.peek {
            p.load(url);
        } else {
            let wv = self.build_own(url);
            self.delegate.peek_id.set(Some(wv.id()));
            self.peek = Some(wv);
        }
        if let Some(w) = self.active_webview() {
            w.set_focused(false);
        }
        if let Some(p) = &self.peek {
            p.set_focused(true);
        }
        self.window.request_redraw();
    }

    fn close_peek(&mut self) {
        if let Some(p) = self.peek.take() {
            self.forget(p.id());
            self.delegate.peek_id.set(None);
            // 웹뷰를 놓으면 Servo가 닫고, 따로 쓰던 렌더링 영역(WebRender)도 해제된다
            drop(p);
            self.trim_at = Some(Instant::now() + Duration::from_secs(3));
        }
        if let Some(w) = self.active_webview() {
            w.set_focused(true);
        }
        self.window.request_redraw();
    }

    /// Peek를 탭으로 (다시 불러오지 않는다). `tile`이면 지금 탭 옆에 타일로
    fn peek_to_tab(&mut self, tile: bool) {
        let Some(p) = self.peek.take() else { return };
        self.delegate.peek_id.set(None);
        *self.delegate.status.borrow_mut() = None;
        let id = self.alloc_id();
        let now = self.now();
        self.life.open(id, now);
        let at = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(at, Tab::awake(id, p));
        if tile {
            self.tile_with(at);
        } else {
            self.activate(at);
        }
    }

    /// 지금 탭 옆에 `i`번째 탭을 타일로 놓는다 (최대 4개)
    fn tile_with(&mut self, i: usize) {
        let (Some(a), Some(b)) = (self.tabs.get(self.active).map(|t| t.id), self.tabs.get(i).map(|t| t.id)) else {
            return;
        };
        if a == b {
            return;
        }
        if self.tiles.contains(&a) {
            if !self.tiles.contains(&b) && self.tiles.len() < panes::MAX_TILES {
                self.tiles.push(b);
            }
        } else {
            self.tiles = vec![a, b];
        }
        self.ensure_own_contexts();
        self.focus_life();
        self.window.request_redraw();
    }

    /// 타일의 웹뷰들은 서로 다른 렌더링 영역을 써야 동시에 보인다. 잠든 탭은 깨우고,
    /// 공용 영역을 쓰는 탭이 둘 이상이면 두 번째부터 따로 그리는 영역에서 다시 연다 (페이지를 다시 불러온다)
    fn ensure_own_contexts(&mut self) {
        let mut shared_used = false;
        for k in 0..self.tiles.len() {
            let Some(i) = self.index_of(self.tiles[k]) else { continue };
            if self.tabs[i].is_asleep() {
                self.wake(i);
            }
            let Some(old) = self.tabs[i].wv.clone() else { continue };
            if self.ctx_of.contains_key(&old.id()) {
                continue;
            }
            if !shared_used {
                shared_used = true;
                continue;
            }
            let url = old.url().unwrap_or_else(|| Url::parse("about:blank").expect("고정 주소"));
            let new = self.build_own(url);
            self.forget(old.id());
            self.tabs[i].wv = Some(new);
        }
    }
}

impl Browser {
    /// 열린 모든 페이지에 다크 모드 설정을 바로 반영
    fn apply_dark_all(&self) {
        let all = self.tabs.iter().chain(self.spaces.iter().flat_map(|s| s.tabs.iter()));
        for w in all.filter_map(|t| t.wv.as_ref()).chain(self.peek.iter()) {
            self.delegate.apply_dark(w);
        }
    }

    fn active_host(&self) -> String {
        self.tabs.get(self.active).map(|t| eve_shield::host_of(&t.url)).unwrap_or_default()
    }

    fn reload_active(&self) {
        if let Some(w) = self.active_webview() {
            w.reload();
        }
    }

    /// 지금 사이트의 꾸미기를 바꾸고 페이지에 바로 다시 넣는다
    fn edit_site(&mut self, f: impl FnOnce(&mut sitejs::SiteCfg)) {
        let host = self.active_host();
        if host.is_empty() {
            return;
        }
        {
            let mut sites = self.delegate.sites.borrow_mut();
            let c = sites.entry(host.clone()).or_default();
            f(c);
            if c.is_empty() {
                sites.remove(&host);
            }
        }
        if let Some(w) = self.active_webview() {
            // 다 지웠으면 빈 스타일로 덮어쓴다
            let empty = sitejs::SiteCfg { css: " ".into(), ..Default::default() };
            if self.delegate.sites.borrow().get(&host).is_none() {
                if let Some(js) = sitejs::page_script(
                    self.delegate
                        .shield
                        .borrow()
                        .hide_css(&w.url().map(|u| u.to_string()).unwrap_or_default())
                        .as_deref(),
                    Some(&empty),
                ) {
                    w.evaluate_javascript(js, |_| {});
                }
            } else {
                self.delegate.inject(&w);
            }
        }
    }

    /// 사이트 패널 정보, 채울 수 있는 아이디, 팔레트용 비밀번호 목록
    fn site_info(&self, wv: &WebView, url: &str) -> (Option<SiteView>, Vec<String>, Vec<(String, String)>) {
        let host = if url.starts_with("http") { eve_shield::host_of(url) } else { String::new() };
        let sh = self.delegate.shield.borrow();
        let origin = eve_vault::origin_of(url);
        let saved: Vec<String> = match (&self.vault, &origin) {
            (Some(v), Some(o)) => v.find(o).iter().map(|e| e.username.clone()).collect(),
            _ => Vec::new(),
        };
        let cfg = self.delegate.sites.borrow().get(&host).cloned().unwrap_or_default();
        let site = SiteView {
            blocked: self.delegate.blocked.borrow().get(&wv.id()).copied().unwrap_or(0),
            shield_enabled: sh.enabled,
            shield_on_site: !sh.allowed_sites().any(|h| *h == host),
            dark: sitejs::dark_for(self.delegate.web_dark.get(), Some(&cfg)),
            web_dark: self.delegate.web_dark.get(),
            dark_override: cfg.dark,
            unlock: cfg.unlock,
            css: cfg.css,
            lists: match sh.source {
                eve_shield::Source::Lists => "EasyList · EasyPrivacy".into(),
                eve_shield::Source::Fallback => "기본 목록 (전체 목록을 받는 중)".into(),
            },
            logins: saved.len(),
            host,
        };
        // 비밀번호 칸이 있는 페이지이고, 주소가 그때와 같으면 채우기를 보여 준다
        let on_login_page = self.login_pages.get(&wv.id()).is_some_and(|u| u == url);
        let fill = if on_login_page && self.pending_login.is_none() { saved } else { Vec::new() };
        let passwords = self
            .vault
            .as_ref()
            .map(|v| v.entries().iter().map(|e| (e.origin.clone(), e.username.clone())).collect())
            .unwrap_or_default();
        (Some(site), fill, passwords)
    }

    /// 포커스된 로그인 칸 아래 추천 목록 (지금 보는 페이지이고 주소가 그대로일 때만)
    fn login_menu(&self, wv: &WebView, url: &str) -> Option<eve_ui::LoginMenu> {
        let (id, at, kind, r) = self.field_hint.as_ref()?;
        if *id != wv.id() || at != url || self.pending_login.is_some() {
            return None;
        }
        let v = self.vault.as_ref()?;
        let origin = eve_vault::origin_of(url)?;
        let field = egui::Rect::from_min_size(egui::pos2(r[0], r[1]), egui::vec2(r[2], r[3]));
        match kind {
            FieldKind::Login => {
                let users: Vec<String> = v.find(&origin).iter().map(|e| e.username.clone()).collect();
                (!users.is_empty()).then_some(eve_ui::LoginMenu { field, users, generated: None })
            }
            FieldKind::NewPassword => {
                Some(eve_ui::LoginMenu { field, users: Vec::new(), generated: self.generated_pw.clone() })
            }
        }
    }

    /// 저장된 로그인으로 채운다. 지금 페이지의 출처와 저장한 출처가 같을 때만
    fn fill_login(&mut self, i: usize) {
        let (Some(w), Some(v)) = (self.active_webview(), &self.vault) else { return };
        let Some(url) = w.url().map(|u| u.to_string()) else { return };
        let Some(origin) = eve_vault::origin_of(&url) else { return };
        let Some(e) = v.find(&origin).get(i).copied() else { return };
        w.evaluate_javascript(sitejs::fill_js(&e.username, &e.password), |_| {});
    }
}

fn local_time() -> LocalTime {
    use chrono::{Datelike, Timelike};
    let n = chrono::Local::now();
    LocalTime {
        month: n.month(),
        day: n.day(),
        weekday: n.weekday().num_days_from_monday(),
        hour: n.hour(),
        minute: n.minute(),
        second: n.second(),
    }
}

/// 웹뷰를 `rect`에 그린다: 크기를 맞추고, 그 웹뷰의 렌더링 영역을 화면에 복사한다
/// 웹 페이지를 그린다. `corner`가 있으면(창 유리) 그 반지름만큼 네 모서리 픽셀을 투명하게 지워 둥글게 만든다
/// (모서리 밖이 투명해야 해서 egui로 덮어 칠할 수 없다)
fn paint_webview(
    ui: &mut egui::Ui,
    wv: &WebView,
    ctx: &Rc<OffscreenRenderingContext>,
    rect: egui::Rect,
    scale: f32,
    corner: Option<f32>,
) {
    let size = PhysicalSize::new((rect.width() * scale).round() as u32, (rect.height() * scale).round() as u32);
    if size.width == 0 || size.height == 0 {
        return;
    }
    ui.painter().rect_filled(rect, 0.0_f32, egui::Color32::WHITE);
    let _ = ctx.make_current();
    if ctx.size() != size {
        wv.resize(size);
    }
    wv.paint();
    if let Some(blit) = ctx.render_to_parent_callback() {
        ui.painter().add(egui::PaintCallback {
            rect,
            callback: Arc::new(CallbackFn::new(move |info, painter| {
                let clip = info.viewport_in_pixels();
                let target = ERect::new(
                    Point2D::new(clip.left_px, clip.from_bottom_px),
                    Size2D::new(clip.width_px, clip.height_px),
                );
                blit(painter.gl(), target);
                if let Some(r) = corner {
                    clear_corners(painter.gl(), clip, r * info.pixels_per_point);
                }
            })),
        });
    }
}

/// 사각형(픽셀, 아래 기준)의 네 모서리를 반지름 `r`의 원 바깥만 투명하게 지운다 (한 줄씩 가위질 + 지우기)
fn clear_corners(gl: &egui_glow::glow::Context, clip: egui::epaint::ViewportInPixels, r: f32) {
    use egui_glow::glow::{self, HasContext};
    let rp = r.round() as i32;
    let (x0, y0, w, h) = (clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);
    if rp <= 0 || w < 2 * rp || h < 2 * rp {
        return;
    }
    unsafe {
        gl.enable(glow::SCISSOR_TEST);
        gl.color_mask(true, true, true, true);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        for i in 0..rp {
            let dy = rp as f32 - i as f32 - 0.5;
            let inset = (rp as f32 - (r * r - dy * dy).max(0.0).sqrt()).round() as i32;
            if inset <= 0 {
                continue;
            }
            for y in [y0 + i, y0 + h - 1 - i] {
                gl.scissor(x0, y, inset, 1);
                gl.clear(glow::COLOR_BUFFER_BIT);
                gl.scissor(x0 + w - inset, y, inset, 1);
                gl.clear(glow::COLOR_BUFFER_BIT);
            }
        }
        gl.disable(glow::SCISSOR_TEST);
    }
}

/// 깨우는 중인 탭: 마지막 화면 썸네일을 위쪽에 맞춰 덮는다 (빈 화면 대신)
fn paint_thumb(ui: &mut egui::Ui, tex: &egui::TextureHandle, rect: egui::Rect) {
    let [w, h] = tex.size();
    let shown_h = rect.width() * h as f32 / w.max(1) as f32;
    let img = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), shown_h));
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, 0.0_f32, egui::Color32::WHITE);
    p.image(tex.id(), img, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
    // 다시 불러오는 중임을 알리는 얇은 막대
    let t = ui.input(|i| i.time) as f32;
    let x = rect.min.x + (t * 0.8).fract() * rect.width();
    let bar = egui::Rect::from_min_size(egui::pos2(x - 60.0, rect.min.y), egui::vec2(120.0, 2.0)).intersect(rect);
    p.rect_filled(bar, 1.0_f32, egui::Color32::from_rgb(0x4C, 0x7D, 0xF0));
    ui.ctx().request_repaint();
}

fn map_mouse_button(b: winit::event::MouseButton) -> Option<MouseButton> {
    Some(match b {
        winit::event::MouseButton::Left => MouseButton::Primary,
        winit::event::MouseButton::Right => MouseButton::Secondary,
        winit::event::MouseButton::Middle => MouseButton::Auxiliary,
        winit::event::MouseButton::Back => MouseButton::Back,
        winit::event::MouseButton::Forward => MouseButton::Forward,
        winit::event::MouseButton::Other(_) => return None,
    })
}

fn map_cursor(c: Cursor) -> CursorIcon {
    match c {
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Text | Cursor::VerticalText => CursorIcon::Text,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Help => CursorIcon::Help,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Move | Cursor::AllScroll => CursorIcon::Move,
        Cursor::NotAllowed | Cursor::NoDrop => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::EwResize | Cursor::EResize | Cursor::WResize | Cursor::ColResize => CursorIcon::EwResize,
        Cursor::NsResize | Cursor::NResize | Cursor::SResize | Cursor::RowResize => CursorIcon::NsResize,
        Cursor::NwseResize | Cursor::NwResize | Cursor::SeResize => CursorIcon::NwseResize,
        Cursor::NeswResize | Cursor::NeResize | Cursor::SwResize => CursorIcon::NeswResize,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        _ => CursorIcon::Default,
    }
}

#[derive(Debug)]
struct Wake;

#[derive(Clone)]
struct Waker(EventLoopProxy<Wake>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        let _ = self.0.send_event(Wake);
    }
}
