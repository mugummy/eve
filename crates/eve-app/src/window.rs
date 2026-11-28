//! 브라우저 창: 테두리 없는 winit 창 하나에 egui 크롬(탭·주소·창 버튼)과 Servo 웹 페이지를 합성한다.
//!
//! 그리기 순서 (servoshell과 같은 방식)
//! 1. 모든 탭의 웹뷰는 화면 밖 버퍼(`OffscreenRenderingContext`) 하나를 공유한다. 지금 보는 탭만 그린다
//! 2. egui가 크롬을 배치하고, 남은 콘텐츠 영역 크기로 웹뷰 크기를 맞춘다
//! 3. 콘텐츠 영역에 화면 밖 버퍼를 복사하고(`PaintCallback`), 그 위에 주소 입력 같은 떠 있는 UI를 그린다

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use egui_glow::{CallbackFn, EguiGlow};
use euclid::{Point2D, Rect as ERect, Scale, Size2D};
use eve_engine::servo_backend::{self, servo};
use eve_engine::{EngineOptions, resolve_input};
use eve_ui::dashboard::{self, DashUi, Dashboard, LocalTime};
use eve_ui::panes::{self, PaneAction};
use eve_ui::{
    Action, Backdrop, ChromeState, Command, Frame, HistoryView, Lamp, Look, Painted, Palette, TabView, WindowAction,
};
use servo::{
    CompositionEvent, CompositionState, CreateNewWebViewRequest, Cursor, DevicePoint, EventLoopWaker, ImeEvent,
    InputEvent, LoadStatus, MouseButton, MouseButtonAction, MouseButtonEvent, MouseMoveEvent, NavigationRequest,
    OffscreenRenderingContext, RenderingContext, Servo, WebView, WebViewBuilder, WebViewDelegate, WebViewId,
    WheelDelta, WheelEvent, WheelMode, WindowRenderingContext,
};
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

use crate::keyutils::keyboard_event_from_winit;
use crate::settings::{self, Settings, SpaceCfg};
use crate::{cli, look};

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
        if status == LoadStatus::Complete
            && let Some(url) = webview.url()
        {
            self.visited.borrow_mut().push((url.to_string(), webview.page_title().unwrap_or_default()));
        }
        self.window.request_redraw();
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
    tabs: Vec<WebView>,
    active: usize,
    /// 아직 열지 않은 저장된 탭 (처음 들어갈 때 연다: 안 쓰는 공간은 메모리를 쓰지 않는다)
    pending: Vec<Url>,
    /// 저장된 타일 (열지 않은 탭의 번호)
    pending_tiles: Vec<usize>,
    tiles: Vec<WebViewId>,
    ratio: [f32; 2],
    dash: Dashboard,
}

impl Space {
    fn new(name: String, theme: String) -> Self {
        Space {
            name,
            theme,
            file: None,
            tabs: Vec::new(),
            active: 0,
            pending: Vec::new(),
            pending_tiles: Vec::new(),
            tiles: Vec::new(),
            ratio: [0.5, 0.5],
            dash: Dashboard::default(),
        }
    }
}

/// 이번 프레임에 웹 페이지 자리에 그릴 것
enum View {
    Dashboard,
    Single(WebView),
    /// 타일: 웹뷰들과 포커스된 칸
    Tiles(Vec<WebView>, usize),
}

struct Browser {
    window: Rc<Window>,
    window_ctx: Rc<WindowRenderingContext>,
    offscreen: Rc<OffscreenRenderingContext>,
    servo: Servo,
    egui: EguiGlow,
    palette: Palette,
    chrome: ChromeState,
    delegate: Rc<Delegate>,
    /// 지금 공간의 탭. 다른 공간의 탭은 `spaces[i].tabs`에 숨겨 둔다
    tabs: Vec<WebView>,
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
    tiles: Vec<WebViewId>,
    ratio: [f32; 2],
    peek: Option<WebView>,
    dash_ui: DashUi,
    cursor_pos: PhysicalPosition<f64>,
    modifiers: ModifiersState,
    resize_dir: Option<ResizeDirection>,
    ime_for_page: bool,
    title: String,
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
            .with_min_inner_size(LogicalSize::new(640.0, 400.0));
        let window = Rc::new(event_loop.create_window(attrs)?);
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
        let mut chrome = ChromeState::default();
        chrome.layout = cfg.layout;
        chrome.sidebar_expanded = cfg.sidebar;
        chrome.focus = cfg.focus;
        chrome.glass = cfg.glass;
        let spaces = cfg
            .spaces
            .iter()
            .map(|sp| Space {
                file: sp.file.clone(),
                active: sp.active,
                pending: sp.tabs.iter().filter_map(|t| Url::parse(t).ok()).collect(),
                pending_tiles: sp.tiles.clone(),
                ratio: sp.ratio,
                dash: sp.dash.clone(),
                ..Space::new(sp.name.clone(), sp.theme.clone())
            })
            .collect();
        let mut b = Browser {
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
            cursor_pos: PhysicalPosition::new(0.0, 0.0),
            modifiers: ModifiersState::empty(),
            resize_dir: None,
            ime_for_page: true,
            title: String::new(),
        };
        // 지난 세션의 탭을 열고, 주소를 받았으면 새 탭으로 더한다. 아무것도 없으면 기본 페이지
        let first = cfg.active_space.min(b.spaces.len() - 1);
        let empty = b.spaces[first].pending.is_empty();
        let start = url.or_else(|| empty.then(|| Url::parse(cli::DEFAULT_URL).expect("고정 주소")));
        if let Some(u) = start.clone()
            && empty
        {
            b.spaces[first].pending.push(u);
        }
        b.enter_space(first);
        if let Some(u) = start
            && !empty
        {
            b.new_tab(u);
        }
        b.saved = b.settings().to_text();
        Ok(b)
    }

    fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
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

    /// 웹뷰를 놓아 준다 (닫힘). 따로 그리던 영역도 함께
    fn forget(&mut self, id: WebViewId) {
        self.ctx_of.remove(&id);
        self.shown.remove(&id);
        self.tiles.retain(|t| *t != id);
        if self.tiles.len() < 2 {
            self.tiles.clear();
        }
    }

    fn new_tab(&mut self, url: Url) {
        let webview = self.build_webview(url);
        self.tabs.push(webview);
        self.activate(self.tabs.len() - 1);
    }

    /// 공간 `i`로 들어간다. 지금 탭은 먼저 `spaces[cur_space]`에 넣어 두어야 한다 (`switch_space`가 한다)
    fn enter_space(&mut self, i: usize) {
        let i = i.min(self.spaces.len() - 1);
        self.cur_space = i;
        let pending = std::mem::take(&mut self.spaces[i].pending);
        let pending_tiles = std::mem::take(&mut self.spaces[i].pending_tiles);
        let mut tabs = std::mem::take(&mut self.spaces[i].tabs);
        let mut tiles = std::mem::take(&mut self.spaces[i].tiles);
        for (k, url) in pending.into_iter().enumerate() {
            // 타일의 두 번째 칸부터는 따로 그려야 한다
            let own = pending_tiles.iter().skip(1).any(|&t| t == k);
            let wv = if own { self.build_own(url) } else { self.build_webview(url) };
            tabs.push(wv);
        }
        if !pending_tiles.is_empty() {
            tiles = pending_tiles.iter().filter_map(|&k| tabs.get(k)).map(|w| w.id()).collect();
        }
        self.tabs = tabs;
        self.tiles = tiles;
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
        for w in &self.tabs {
            w.set_focused(false);
            if self.shown.remove(&w.id()) {
                w.hide();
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
        for w in std::mem::take(&mut self.tabs) {
            self.forget(w.id());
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
                // (주소, 웹뷰 id) — 열지 않은 탭은 id가 없다
                let (list, active, tiles, ratio): (Vec<(String, Option<WebViewId>)>, usize, Vec<WebViewId>, [f32; 2]) =
                    if i == self.cur_space {
                        let l = self.tabs.iter().map(|w| (url_of(w), Some(w.id()))).collect();
                        (l, self.active, self.tiles.clone(), self.ratio)
                    } else if !sp.pending.is_empty() {
                        let l = sp.pending.iter().map(|u| (u.to_string(), None)).collect();
                        (l, sp.active, Vec::new(), sp.ratio)
                    } else {
                        let l = sp.tabs.iter().map(|w| (url_of(w), Some(w.id()))).collect();
                        (l, sp.active, sp.tiles.clone(), sp.ratio)
                    };
                // 빈 탭(새 탭)은 저장하지 않는다. 번호가 당겨지므로 타일 번호도 맞춘다
                let kept: Vec<&(String, Option<WebViewId>)> = list.iter().filter(|(u, _)| u != "about:blank").collect();
                let tiles: Vec<usize> = if sp.pending_tiles.is_empty() || i == self.cur_space || sp.pending.is_empty() {
                    tiles.iter().filter_map(|id| kept.iter().position(|(_, w)| *w == Some(*id))).collect()
                } else {
                    sp.pending_tiles.clone()
                };
                let tabs: Vec<String> = kept.iter().map(|(u, _)| u.clone()).collect();
                SpaceCfg {
                    name: sp.name.clone(),
                    theme: sp.theme.clone(),
                    file: sp.file.clone(),
                    active: active.min(tabs.len().saturating_sub(1)),
                    tabs,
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

    /// 탭을 바꾼다. 안 보이는 탭은 숨겨서 Servo가 그리기와 타이머를 줄이게 한다.
    /// 보이기·숨기기는 그릴 때 `sync_visibility`가 맞춘다.
    fn activate(&mut self, index: usize) {
        if let Some(old) = self.tabs.get(self.active)
            && self.active != index
        {
            old.set_focused(false);
        }
        self.active = index.min(self.tabs.len().saturating_sub(1));
        if let Some(wv) = self.tabs.get(self.active) {
            wv.set_focused(!self.chrome.address_open() && self.peek.is_none());
        }
        self.window.request_redraw();
    }

    /// 이번 프레임에 보이는 웹뷰만 `show`, 나머지는 `hide` (바뀐 것만)
    fn sync_visibility(&mut self, visible: &[WebViewId]) {
        let all = self.tabs.iter().chain(self.peek.iter());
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
        self.forget(gone.id());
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

    fn active_webview(&self) -> Option<WebView> {
        self.tabs.get(self.active).cloned()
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
        if egui_resp.repaint {
            self.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => return Flow::Exit,
            WindowEvent::RedrawRequested => return self.redraw(),
            WindowEvent::Resized(size) => {
                self.window_ctx.resize(size);
                self.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                for wv in self.tabs.iter().chain(self.peek.iter()) {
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
                        if let Some(i) = self.tabs.iter().position(|w| w.id() == wv.id())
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
                if event.state == ElementState::Pressed {
                    match self.shortcut(&event) {
                        Some(flow) => return flow,
                        None => {}
                    }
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
            KeyCode::KeyD if cmd => {
                let _ = self.command(Command::AddFavorite(None));
            }
            KeyCode::KeyT if cmd => {
                self.new_tab(Url::parse("about:blank").expect("고정 주소"));
                self.open_address();
            }
            KeyCode::KeyW if cmd => return Some(self.close_tab(self.active)),
            KeyCode::KeyL if cmd => self.open_address(),
            KeyCode::KeyK if cmd => {
                self.chrome.open_palette();
                if let Some(wv) = &wv {
                    wv.set_focused(false);
                }
            }
            KeyCode::KeyF if cmd && m.shift_key() => self.chrome.focus = !self.chrome.focus,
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
        let url = self.active_webview().and_then(|w| w.url()).map(|u| u.to_string()).unwrap_or_default();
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
            self.tabs.push(wv);
            self.activate(self.tabs.len() - 1);
        }
        let closed: Vec<WebViewId> = self.delegate.closed.borrow_mut().drain(..).collect();
        for id in closed {
            if self.peek.as_ref().is_some_and(|p| p.id() == id) {
                self.close_peek();
            } else if let Some(i) = self.tabs.iter().position(|w| w.id() == id) {
                let _ = self.close_tab(i);
            }
        }
        let peeks: Vec<Url> = self.delegate.peek_requests.borrow_mut().drain(..).collect();
        if let Some(url) = peeks.into_iter().last() {
            self.open_peek(url);
        }
    }

    fn redraw(&mut self) -> Flow {
        self.servo.spin_event_loop();
        self.absorb_servo_requests();
        let Some(webview) = self.active_webview() else { return Flow::Exit };
        let visited: Vec<(String, String)> = self.delegate.visited.borrow_mut().drain(..).collect();
        for (url, title) in visited {
            settings::remember(&mut self.history, &url, &title);
            self.history_dirty = true;
        }

        let tabs: Vec<TabView> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, w)| TabView {
                title: w.page_title().unwrap_or_default(),
                url: w.url().map(|u| u.to_string()).unwrap_or_default(),
                loading: w.load_status() != LoadStatus::Complete,
                lamp: if i == self.active { Lamp::Active } else { Lamp::Background },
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
        let active_id = webview.id();
        let view = if self.tiles.len() >= 2 && self.tiles.contains(&active_id) {
            let wvs: Vec<WebView> =
                self.tiles.iter().filter_map(|id| self.tabs.iter().find(|w| w.id() == *id)).cloned().collect();
            let k = wvs.iter().position(|w| w.id() == active_id).unwrap_or(0);
            View::Tiles(wvs, k)
        } else if is_blank(&webview) {
            View::Dashboard
        } else {
            View::Single(webview.clone())
        };
        let mut visible: Vec<WebViewId> = match &view {
            View::Dashboard => Vec::new(),
            View::Single(w) => vec![w.id()],
            View::Tiles(ws, _) => ws.iter().map(|w| w.id()).collect(),
        };
        visible.extend(self.peek.iter().map(|p| p.id()));
        self.sync_visibility(&visible);
        let ctxs: HashMap<WebViewId, Rc<OffscreenRenderingContext>> = match &view {
            View::Dashboard => HashMap::new(),
            View::Single(w) => [(w.id(), self.ctx(w))].into(),
            View::Tiles(ws, _) => ws.iter().map(|w| (w.id(), self.ctx(w))).collect(),
        };
        let peek = self.peek.clone().map(|p| {
            let ctx = self.ctx(&p);
            let title = p.page_title().unwrap_or_default();
            let url = p.url().map(|u| u.to_string()).unwrap_or_default();
            (p, ctx, title, url)
        });
        let theme = self.spaces[self.cur_space].theme.clone();
        let now = local_time();
        let recent: Vec<HistoryView> = self.history.iter().take(12).cloned().collect();
        let frame = Frame {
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
        };
        let (egui, palette, chrome) = (&mut self.egui, &self.palette, &mut self.chrome);
        let (dash_ui, dash, ratio) = (&mut self.dash_ui, &mut self.spaces[self.cur_space].dash, &mut self.ratio);
        let mut actions = Vec::new();
        let mut content = egui::Rect::NOTHING;
        let mut covers = Vec::new();
        let mut hits: Vec<(egui::Rect, WebView)> = Vec::new();
        let mut pane_actions = Vec::new();
        let mut peek_out = None;
        let mut dash_changed = false;
        egui.run(&self.window, |ui| {
            let mut paint_page = |ui: &mut egui::Ui, lk: &Look, rect: egui::Rect| -> Painted {
                let mut painted = Painted::default();
                match &view {
                    View::Dashboard => {
                        let o = dashboard::draw(ui, lk, dash_ui, dash, rect, now, &recent);
                        painted.dock = o.search;
                        painted.open_palette = o.open_palette;
                        if let Some(u) = o.navigate {
                            painted.actions.push(Action::Navigate(u));
                        }
                        dash_changed |= o.changed;
                    }
                    View::Single(w) => {
                        paint_webview(ui, w, &ctxs[&w.id()], rect, scale);
                        painted.pages.push(rect);
                        hits.push((rect, w.clone()));
                    }
                    View::Tiles(ws, k) => {
                        let panes = panes::layout(rect, ws.len(), *ratio);
                        for (w, r) in ws.iter().zip(&panes) {
                            paint_webview(ui, w, &ctxs[&w.id()], *r, scale);
                            hits.push((*r, w.clone()));
                        }
                        pane_actions = panes::chrome(ui, lk, rect, &panes, *k, ratio);
                        painted.covers = panes::covers(&panes, ui.input(|i| i.pointer.hover_pos()));
                        painted.pages = panes;
                    }
                }
                if let Some((p, ctx, title, url)) = &peek {
                    let o = panes::peek(ui, lk, ui.max_rect(), title, url);
                    paint_webview(ui, p, ctx, o.page, scale);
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
        let _ = dash_changed; // 대시보드는 설정에 들어 있어 아래 save()가 바뀐 것을 저장한다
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
            // (Peek·타일 모두 마지막으로 커서를 바꾼 페이지의 커서)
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
        self.egui.paint(&self.window);
        self.window_ctx.present();
        if self.egui.egui_ctx.has_requested_repaint() {
            self.window.request_redraw();
        }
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
        match c {
            Command::CloseTab => return self.close_tab(self.active),
            Command::SetLayout(l) => self.chrome.layout = l,
            Command::ToggleSidebar => self.chrome.sidebar_expanded = !self.chrome.sidebar_expanded,
            Command::ToggleFocus => self.chrome.focus = !self.chrome.focus,
            Command::ToggleGlass => self.chrome.glass = !self.chrome.glass,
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
                    None => match self.active_webview() {
                        Some(w) if !is_blank(&w) => (url_of(&w), w.page_title().unwrap_or_default()),
                        _ => return Flow::Continue,
                    },
                };
                self.spaces[self.cur_space].dash.add_favorite(&url, &title);
            }
            Command::EditDashboard => {
                if !self.active_webview().is_some_and(|w| is_blank(&w)) {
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
        let at = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(at, p);
        if tile {
            self.tile_with(at);
        } else {
            self.activate(at);
        }
    }

    /// 지금 탭 옆에 `i`번째 탭을 타일로 놓는다 (최대 4개)
    fn tile_with(&mut self, i: usize) {
        let (Some(a), Some(b)) = (self.active_webview(), self.tabs.get(i).cloned()) else { return };
        if a.id() == b.id() {
            return;
        }
        if self.tiles.contains(&a.id()) {
            if !self.tiles.contains(&b.id()) && self.tiles.len() < panes::MAX_TILES {
                self.tiles.push(b.id());
            }
        } else {
            self.tiles = vec![a.id(), b.id()];
        }
        self.ensure_own_contexts();
        self.window.request_redraw();
    }

    /// 타일의 웹뷰들은 서로 다른 렌더링 영역을 써야 동시에 보인다.
    /// 공용 영역을 쓰는 탭이 둘 이상이면, 두 번째부터 따로 그리는 영역에서 다시 연다 (페이지를 다시 불러온다)
    fn ensure_own_contexts(&mut self) {
        let mut shared_used = false;
        for k in 0..self.tiles.len() {
            let id = self.tiles[k];
            let Some(i) = self.tabs.iter().position(|w| w.id() == id) else { continue };
            if self.ctx_of.contains_key(&id) {
                continue;
            }
            if !shared_used {
                shared_used = true;
                continue;
            }
            let old = self.tabs[i].clone();
            let url = old.url().unwrap_or_else(|| Url::parse("about:blank").expect("고정 주소"));
            let new = self.build_own(url);
            self.tiles[k] = new.id();
            self.shown.remove(&old.id());
            self.tabs[i] = new;
        }
    }
}

fn url_of(w: &WebView) -> String {
    w.url().map(|u| u.to_string()).unwrap_or_else(|| "about:blank".into())
}

/// 새 탭(빈 페이지)인가: 대시보드를 보여 준다
fn is_blank(w: &WebView) -> bool {
    w.url().is_none_or(|u| u.as_str() == "about:blank")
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
fn paint_webview(ui: &mut egui::Ui, wv: &WebView, ctx: &Rc<OffscreenRenderingContext>, rect: egui::Rect, scale: f32) {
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
                blit(painter.gl(), target)
            })),
        });
    }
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
