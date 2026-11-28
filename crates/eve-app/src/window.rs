//! 브라우저 창: 테두리 없는 winit 창 하나에 egui 크롬(탭·주소·창 버튼)과 Servo 웹 페이지를 합성한다.
//!
//! 그리기 순서 (servoshell과 같은 방식)
//! 1. 모든 탭의 웹뷰는 화면 밖 버퍼(`OffscreenRenderingContext`) 하나를 공유한다. 지금 보는 탭만 그린다
//! 2. egui가 크롬을 배치하고, 남은 콘텐츠 영역 크기로 웹뷰 크기를 맞춘다
//! 3. 콘텐츠 영역에 화면 밖 버퍼를 복사하고(`PaintCallback`), 그 위에 주소 입력 같은 떠 있는 UI를 그린다

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use egui_glow::{CallbackFn, EguiGlow};
use euclid::{Point2D, Rect as ERect, Scale, Size2D};
use eve_engine::servo_backend::{self, servo};
use eve_engine::{EngineOptions, resolve_input};
use eve_ui::{Action, Backdrop, ChromeState, Command, Frame, HistoryView, Lamp, Palette, TabView, WindowAction};
use servo::{
    CompositionEvent, CompositionState, CreateNewWebViewRequest, Cursor, DevicePoint, EventLoopWaker, ImeEvent,
    InputEvent, LoadStatus, MouseButton, MouseButtonAction, MouseButtonEvent, MouseMoveEvent,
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
                name: sp.name.clone(),
                theme: sp.theme.clone(),
                file: sp.file.clone(),
                tabs: Vec::new(),
                active: sp.active,
                pending: sp.tabs.iter().filter_map(|t| Url::parse(t).ok()).collect(),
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
        let mut tabs = std::mem::take(&mut self.spaces[i].tabs);
        for url in pending {
            tabs.push(self.build_webview(url));
        }
        self.tabs = tabs;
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
        if let Some(w) = self.tabs.get(self.active) {
            w.set_focused(false);
            w.hide();
        }
        let cur = &mut self.spaces[self.cur_space];
        cur.tabs = std::mem::take(&mut self.tabs);
        cur.active = self.active;
        self.enter_space(i);
    }

    fn new_space(&mut self) {
        let n = self.spaces.len() + 1;
        // 다음 기본 테마로 (공간마다 다른 색이면 지금 어느 공간인지 바로 보인다)
        let used: Vec<&str> = self.spaces.iter().map(|s| s.theme.as_str()).collect();
        let theme = eve_ui::wallpaper::BUILTIN.iter().map(|(id, _)| *id).find(|id| !used.contains(id)).unwrap_or("ink");
        self.spaces.push(Space {
            name: format!("공간 {n}"),
            theme: theme.into(),
            file: None,
            tabs: Vec::new(),
            active: 0,
            pending: Vec::new(),
        });
        self.switch_space(self.spaces.len() - 1);
    }

    fn close_space(&mut self) {
        if self.spaces.len() < 2 {
            return;
        }
        self.tabs.clear();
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
                let (tabs, active): (Vec<String>, usize) = if i == self.cur_space {
                    (self.tabs.iter().filter_map(|w| w.url()).map(|u| u.to_string()).collect(), self.active)
                } else if !sp.pending.is_empty() {
                    (sp.pending.iter().map(|u| u.to_string()).collect(), sp.active)
                } else {
                    (sp.tabs.iter().filter_map(|w| w.url()).map(|u| u.to_string()).collect(), sp.active)
                };
                let tabs: Vec<String> = tabs.into_iter().filter(|u| u != "about:blank").collect();
                SpaceCfg {
                    name: sp.name.clone(),
                    theme: sp.theme.clone(),
                    file: sp.file.clone(),
                    active: active.min(tabs.len().saturating_sub(1)),
                    tabs,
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
    fn activate(&mut self, index: usize) {
        if let Some(old) = self.tabs.get(self.active)
            && self.active != index
        {
            old.set_focused(false);
            old.hide();
        }
        self.active = index.min(self.tabs.len().saturating_sub(1));
        if let Some(wv) = self.tabs.get(self.active) {
            wv.show();
            wv.set_focused(!self.chrome.address_open());
        }
        self.window.request_redraw();
    }

    fn close_tab(&mut self, index: usize) -> Flow {
        if index >= self.tabs.len() {
            return Flow::Continue;
        }
        self.tabs.remove(index);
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

    fn in_content(&self, p: PhysicalPosition<f64>) -> bool {
        let s = self.scale();
        let p = egui::pos2(p.x as f32 / s, p.y as f32 / s);
        !self.chrome.address_open() && self.content.contains(p) && !self.covers.iter().any(|c| c.contains(p))
    }

    fn to_page_point(&self, p: PhysicalPosition<f64>) -> DevicePoint {
        let s = self.scale();
        DevicePoint::new(p.x as f32 - self.content.min.x * s, p.y as f32 - self.content.min.y * s)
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
                for wv in &self.tabs {
                    wv.set_hidpi_scale_factor(Scale::new(scale_factor as f32));
                }
                self.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = position;
                self.update_resize_edge();
                if self.resize_dir.is_none()
                    && self.in_content(position)
                    && let Some(wv) = self.active_webview()
                {
                    wv.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(
                        self.to_page_point(position).into(),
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
                if self.in_content(self.cursor_pos)
                    && let Some(wv) = self.active_webview()
                {
                    if state == ElementState::Pressed {
                        // 페이지를 누르면 키보드도 페이지로 간다
                        self.egui.egui_ctx.memory_mut(|m| {
                            if let Some(id) = m.focused() {
                                m.surrender_focus(id);
                            }
                        });
                        wv.set_focused(true);
                    }
                    let Some(button) = map_mouse_button(button) else { return Flow::Continue };
                    let action =
                        if state == ElementState::Pressed { MouseButtonAction::Down } else { MouseButtonAction::Up };
                    let point = self.to_page_point(self.cursor_pos);
                    wv.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(action, button, point.into())));
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.in_content(self.cursor_pos)
                    && let Some(wv) = self.active_webview()
                {
                    let (x, y, mode) = match delta {
                        MouseScrollDelta::LineDelta(dx, dy) => {
                            ((dx * 76.0) as f64, (dy * 76.0) as f64, WheelMode::DeltaLine)
                        }
                        MouseScrollDelta::PixelDelta(d) => (d.x, d.y, WheelMode::DeltaPixel),
                    };
                    let point = self.to_page_point(self.cursor_pos);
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
                    && let Some(wv) = self.active_webview()
                {
                    wv.notify_input_event(InputEvent::Keyboard(keyboard_event_from_winit(&event, self.modifiers)));
                }
            }
            WindowEvent::Ime(ime) => {
                if self.page_has_keyboard()
                    && let Some(wv) = self.active_webview()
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
            self.tabs.push(wv);
            self.activate(self.tabs.len() - 1);
        }
        let closed: Vec<WebViewId> = self.delegate.closed.borrow_mut().drain(..).collect();
        for id in closed {
            if let Some(i) = self.tabs.iter().position(|w| w.id() == id) {
                let _ = self.close_tab(i);
            }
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
            theme: &self.spaces[self.cur_space].theme,
            backdrop: self.backdrop.as_ref(),
        };
        let _ = self.offscreen.make_current();
        let (egui, palette, chrome, offscreen) = (&mut self.egui, &self.palette, &mut self.chrome, &self.offscreen);
        let mut actions = Vec::new();
        let mut content = egui::Rect::NOTHING;
        let mut covers = Vec::new();
        egui.run(&self.window, |ui| {
            let mut paint_page = |ui: &mut egui::Ui, rect: egui::Rect| {
                let size =
                    PhysicalSize::new((rect.width() * scale).round() as u32, (rect.height() * scale).round() as u32);
                if size.width == 0 || size.height == 0 {
                    return;
                }
                if offscreen.size() != size {
                    webview.resize(size);
                }
                webview.paint();
                if let Some(blit) = offscreen.render_to_parent_callback() {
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
            };
            let drawn = eve_ui::chrome::draw(ui, palette, chrome, &frame, &mut paint_page);
            actions = drawn.actions;
            content = drawn.content;
            covers = drawn.covers;
        });
        self.content = content;
        self.covers = covers;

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
        }
        self.window.request_redraw();
        Flow::Continue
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
