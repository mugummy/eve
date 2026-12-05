//! 브라우저 창: 테두리 없는 winit 창 하나에 egui 크롬(탭·주소·창 버튼)과 크롬 엔진(CEF) 웹 페이지를 합성한다.
//!
//! 그리기 (wgpu)
//! 1. 페이지마다 엔진이 화면을 GPU 텍스처로 준다 (GPU가 없으면 CPU 그림). 복사하지 않고 egui 텍스처로 등록한다 (`compose`)
//! 2. egui가 크롬을 배치하고, 남은 콘텐츠 영역 크기로 페이지 크기를 맞춘다. 보는 탭·Peek·타일은 각자 텍스처라 동시에 보인다
//! 3. 다음 화면은 앱이 모니터 주사율에 맞춰 부른다 (`FrameDriver`, external begin frame)
//!
//! 탭 수명 주기 (`docs/architecture.md` 3장, `eve-lifecycle`)
//! - 안 본 지 오래된 탭은 잠든다: 웹뷰를 내리고 주소·제목·썸네일·스크롤 위치만 남긴다
//! - 잠든 채로 오래되면 보관함으로 간다 (탭 목록에서 숨김, 팔레트·메모리 창에서 찾는다)
//! - Eve 전체 메모리가 예산을 넘으면 오래 안 본 탭부터 재운다
//! - 다시 켜면 모든 탭이 잠든 채로 복원되고, 보는 탭만 불러온다

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eve_engine::cef_backend::{CefConfig, CefEngine};
use eve_engine::frames::FrameDriver;
use eve_engine::pump::{HighResTimer, PumpClock};
use eve_engine::{CursorKind, Engine, InputEvent, OpenKind, PageEvent, PageId, resolve_input};
use eve_lifecycle::{Lifecycle, Policy, TabState, Transition};
use eve_shield::Shield;
use eve_ui::dashboard::{self, DashUi, Dashboard, LocalTime};
use eve_ui::panes::{self, PaneAction};
use eve_ui::{
    Action, Backdrop, ChromeState, Command, Frame, HistoryView, Lamp, Look, MemoryView, Painted, Palette, SaveLogin,
    SiteView, TabView, WindowAction,
};
use eve_vault::Vault;
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

use crate::settings::{self, ARCHIVE_MAX, SavedTab, Settings, SpaceCfg};
use crate::site::{self as sitejs, FieldKind, LoginSignal};
use crate::tabs::{self, Probe, Tab, TabId};

use crate::{cli, look};
use compose::Compose;
use hooks::{ConsoleAction, HookCtx, LoadPhase};
pub use pages::PageState;
use pages::Pages;

mod agent;
mod boost;
mod compose;
mod custom;
mod dl;
mod dragsearch;
mod exts;
mod guard;
mod hooks;
mod input;
mod menu;
mod ostab;
mod pages;
mod pip;
mod reader;
mod side;
mod update;

/// 수명 주기·예산 점검 주기
const TICK: Duration = Duration::from_secs(5);
/// 페이지에 보호 조건(소리·입력)과 스크롤 위치를 물어보는 주기
const PROBE_EVERY: Duration = Duration::from_secs(20);
/// 엔진의 알림이 없어도 이만큼마다 엔진을 돌린다 (CEF 권장값, 측정 도구와 같다: `docs/bench/README.md`)
const PUMP_MAX_IDLE: Duration = Duration::from_millis(33);
/// Peek 페이지를 `Pages`에 둘 때 쓰는 탭 번호 (실제 탭 번호와 겹치지 않는다)
const PEEK_TAB: TabId = TabId::MAX;
/// 옆 패널의 웹 패널 페이지 (`Pages`에는 이 번호로)
const PANEL_TAB: TabId = TabId::MAX - 1;

/// 페이지 스크립트 결과를 받을 곳
pub(crate) enum Reply {
    /// 소리·입력·스크롤·JS 메모리 물음 (`tabs::PROBE_JS`)
    Probe(TabId),
    /// AI 에이전트가 기다리는 결과
    Slot(agent::Slot),
    /// 영상 조작 결과 (상태 줄에 띄울 글)
    Media,
    /// 화면 속 화면에 쓸 영상 자리 (`media::VIDEO_RECT_JS`). `open`: 열려고 물었다 (아니면 열린 창의 자리 고치기)
    PipRect { tab: TabId, open: bool },
}

/// `smoke`: 창을 열어 그 주소의 화면이 그려지는지 보고 끝낸다 (CI용, `--smoke`)
/// 창을 어떻게 쓰는가
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Window,
    /// 연기 시험 (CI)
    Smoke,
    /// 영상 측정: 페이지 제목이 `VIDEO_DONE_TITLE`이 되면 끝낸다 (결과는 페이지가 측정 서버로 보낸다)
    Video,
}

/// 창 화면을 내보내는 방식. 기본은 수직 동기. 진단용 `EVE_PRESENT_MODE=novsync`는 기다리지 않는다
/// (수직 동기가 주 스레드를 막아 엔진 처리·화면 부름이 늦어지는지 측정에서 가른다)
fn present_mode() -> wgpu::PresentMode {
    present_mode_from(std::env::var("EVE_PRESENT_MODE").ok().as_deref())
}

fn present_mode_from(v: Option<&str>) -> wgpu::PresentMode {
    match v {
        Some("novsync") => wgpu::PresentMode::AutoNoVsync,
        _ => wgpu::PresentMode::AutoVsync,
    }
}

/// 영상 측정 진단: 반복 루프가 화면을 부른 수, 창을 다시 그린 수·시간
#[derive(Default)]
struct LoopStats {
    begin_frames: u64,
    redraws: u64,
    redraw_total: Duration,
    redraw_max: Duration,
    /// 그중 GPU에 그리고 화면에 내보내기 (paint_and_update_textures)
    paint_total: Duration,
    /// 그중 egui 화면 계산(입력·UI 코드·동작 처리)과 도형 만들기
    ui_total: Duration,
    tess_total: Duration,
    /// egui가 GPU로 올린 텍스처 크기 (바이트)
    upload_bytes: u64,
    /// 그리기 앞부분 구간별 합 (이름, 시간)
    spans: Vec<(&'static str, Duration)>,
}

impl LoopStats {
    fn span(&mut self, name: &'static str, took: Duration) {
        match self.spans.iter_mut().find(|(n, _)| *n == name) {
            Some((_, d)) => *d += took,
            None => self.spans.push((name, took)),
        }
    }

    fn redraw(&mut self, took: Duration) {
        self.redraws += 1;
        self.redraw_total += took;
        self.redraw_max = self.redraw_max.max(took);
    }

    fn summary(&self) -> String {
        let avg = self.redraw_total.as_secs_f64() * 1000.0 / self.redraws.max(1) as f64;
        let per = |d: Duration| d.as_secs_f64() * 1000.0 / self.redraws.max(1) as f64;
        format!(
            "화면 부름 {}, 다시 그림 {} (평균 {:.1}ms: UI {:.1}ms, 도형 {:.1}ms, GPU 그리기 {:.1}ms / 최대 {:.1}ms), 텍스처 올림 {} KB",
            self.begin_frames,
            self.redraws,
            avg,
            per(self.ui_total),
            per(self.tess_total),
            per(self.paint_total),
            self.redraw_max.as_secs_f64() * 1000.0,
            self.upload_bytes / 1024
        ) + &self.spans.iter().map(|(n, d)| format!(", {n} {:.1}ms", per(*d))).collect::<String>()
    }
}

/// 측정 페이지(tests/pages/video.html)가 결과를 보낸 뒤 다는 제목
pub const VIDEO_DONE_TITLE: &str = "eve-bench:done";
/// 영상 측정을 기다리는 최대 시간
const VIDEO_TIMEOUT: Duration = Duration::from_secs(120);

pub fn run(url: Option<String>, profile: Option<PathBuf>, mode: Mode) -> Result<(), Box<dyn Error>> {
    let url = url.map(|u| Url::parse(&u)).transpose()?;
    let event_loop = EventLoop::with_user_event().build()?;
    let dir = profile.or_else(settings::default_dir);
    let mut app = App::Starting { proxy: event_loop.create_proxy(), url, dir, mode };
    event_loop.run_app(&mut app)?;
    let code = match &app {
        App::Done(code) => *code,
        _ => 0,
    };
    if code != 0 {
        return Err(format!("연기 시험 실패 (코드 {code})").into());
    }
    Ok(())
}

enum App {
    Starting { proxy: EventLoopProxy<Wake>, url: Option<Url>, dir: Option<PathBuf>, mode: Mode },
    Running(Box<Browser>),
    Done(i32),
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let App::Starting { proxy, url, dir, mode } = self else { return };
        match Browser::new(event_loop, proxy.clone(), url.clone(), dir.clone(), *mode) {
            Ok(b) => *self = App::Running(Box::new(b)),
            Err(e) => {
                eprintln!("창을 준비하지 못했습니다: {e}");
                *self = App::Done(1);
                event_loop.exit();
            }
        }
    }

    /// 엔진이 깨웠다 (할 일은 `about_to_wait`에서)
    fn user_event(&mut self, _: &ActiveEventLoop, _: Wake) {}

    /// 이벤트를 다 처리한 뒤: 엔진을 돌리고, 화면 박자를 넣고, 다음 할 일(엔진·화면·egui) 시각까지 잠든다
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let App::Running(b) = self else { return };
        if b.engine_tick() == Flow::Exit {
            self.finish(event_loop);
            return;
        }
        // 창은 이벤트 루프가 있어야 만들 수 있다: 영상 자리를 받은 뒤 여기서 연다
        b.open_pending_pip(event_loop);
        let now = Instant::now();
        let egui_due = *b.repaint_at.lock().unwrap_or_else(|e| e.into_inner());
        if egui_due.is_some_and(|t| t <= now) {
            *b.repaint_at.lock().unwrap_or_else(|e| e.into_inner()) = None;
            b.window.request_redraw();
        }
        // 한가하거나 창이 안 보이면 덜 깬다 (엔진이 바라는 일은 알림이 바로 깨운다)
        let idle = b.frames.pump_idle(now);
        let wake = [egui_due.filter(|t| *t > now), b.clock.next_due(), b.frames.next_at(), Some(now + idle)]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(now + idle);
        event_loop.set_control_flow(ControlFlow::WaitUntil(wake.max(now)));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let App::Running(b) = self else { return };
        if b.pip.as_ref().is_some_and(|p| p.window_id() == id) {
            b.on_pip_event(&event);
            return;
        }
        if id != b.window.id() {
            return; // 닫은 PiP 창이 남긴 이벤트
        }
        if b.on_window_event(event) == Flow::Exit {
            self.finish(event_loop);
        }
    }
}

impl App {
    /// 설정을 저장하고 엔진을 끈 뒤 끝낸다 (렌더러·GPU 프로세스가 남지 않게)
    fn finish(&mut self, event_loop: &ActiveEventLoop) {
        let App::Running(b) = std::mem::replace(self, App::Done(0)) else { return };
        let mut b = *b;
        b.save();
        b.save_notes(true);
        let code = b.smoke_code().or(b.video_code);
        let Browser { pages, .. } = b;
        pages.into_engine().shutdown();
        if let Some(code) = code {
            // 렌더러·GPU·유틸리티 프로세스는 엔진을 끄면 끝난다 (잠깐 기다린다).
            // zygote(Linux, 종류 Other)는 앱 프로세스가 끝날 때 함께 끝난다 → CI가 앱이 끝난 뒤 따로 확인한다
            use eve_engine::procs::ProcKind;
            let workers = || {
                eve_engine::procs::process_tree(std::process::id())
                    .into_iter()
                    .filter(|p| matches!(p.kind, ProcKind::Renderer | ProcKind::Gpu | ProcKind::Utility))
                    .collect::<Vec<_>>()
            };
            let start = Instant::now();
            let mut left = workers();
            while !left.is_empty() && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(100));
                left = workers();
            }
            let n = left.len();
            println!("child processes after quit: {n}");
            for p in &left {
                println!("  남은 프로세스: pid {} {:?} {}", p.pid, p.kind, p.exe);
            }
            *self = App::Done(if code == 0 && n == 0 { 0 } else { 1 });
        }
        event_loop.exit();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Continue,
    Exit,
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
    /// 밝기·강조색·내 색·빛무리 (`settings::SpaceCfg`와 같은 뜻)
    mode: eve_theme::ModeChoice,
    accent: Option<f64>,
    hue: f64,
    spec: Option<eve_theme::ThemeSpec>,
    glow: Vec<(u8, u8, u8)>,
    /// 탭 쌓기 (이름·접힘). 탭은 `Tab::stack`으로 가리킨다
    stacks: Vec<eve_ui::chrome::StackView>,
    /// 저장한 분할 배치
    layouts: Vec<crate::settings::SplitLayout>,
}

impl Space {
    /// 배경과 색을 만들 재료
    fn look_src(&self) -> look::Src {
        look::Src {
            theme: self.theme.clone(),
            file: self.file.clone(),
            mode: self.mode,
            accent: self.accent,
            hue: self.hue,
            spec: self.spec,
            glow: self.glow.clone(),
        }
    }

    /// 배경과 색을 이것으로 바꾼다 (AI 테마 미리보기·되돌리기)
    fn set_look_src(&mut self, s: look::Src) {
        self.theme = s.theme;
        self.file = s.file;
        self.mode = s.mode;
        self.accent = s.accent;
        self.hue = s.hue;
        self.spec = s.spec;
        self.glow = s.glow;
    }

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
            mode: eve_theme::ModeChoice::FollowBackground,
            accent: None,
            hue: 262.0,
            spec: None,
            glow: Vec::new(),
            stacks: Vec::new(),
            layouts: Vec::new(),
        }
    }
}

/// 이번 프레임에 웹 페이지 자리에 그릴 것
enum View {
    Dashboard,
    /// 페이지와, 깨우는 중이면 그 위에 덮을 썸네일
    Single(PageId, Option<egui::TextureHandle>),
    /// 타일: 페이지들과 포커스된 칸
    Tiles(Vec<PageId>, usize),
    /// OS 엔진 탭: 페이지 자리에 OS 웹뷰가 올라온다 (웹뷰가 비킨 동안 보이는 안내와 엔진 이름)
    Os(&'static str),
}

struct Browser {
    window: Arc<Window>,
    /// egui가 원하는 다음 그리기 시각
    repaint_at: Arc<Mutex<Option<Instant>>>,
    /// wgpu로 창에 그린다 (엔진의 GPU 화면과 같은 장치)
    painter: egui_wgpu::winit::Painter,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    /// 크롬 엔진과 탭별 페이지
    pages: Pages<CefEngine, Reply>,
    compose: Compose,
    /// 엔진을 돌릴 때 (엔진의 요청) · 다음 화면을 부를 때 (모니터 주사율)
    clock: PumpClock,
    frames: FrameDriver,
    _timer: HighResTimer,
    // 0.1.0의 Servo Delegate가 갖던 페이지 설정
    shield: Arc<RwLock<Shield>>,
    blocked: Arc<Mutex<HashMap<PageId, u32>>>,
    /// 위험한 사이트 경고 (목록·허락·탭마다 경고)
    guard: guard::GuardState,
    sites: sitejs::Sites,
    web_dark: bool,
    watch_logins: bool,
    exts: Vec<eve_ai::ext::Extension>,
    /// 확장 브라우저 코드 실행기
    ext_host: eve_ext::Host,
    /// 확장에 보낼 사건 (대상 확장, 사건). `None`은 모두에게
    ext_queue: std::collections::VecDeque<(Option<String>, eve_ext::Event)>,
    /// 첫 루프에서 확장들을 올렸는가
    ext_started: bool,
    /// OS 엔진 (처음 OS 엔진 탭을 열 때 만든다. 쿠키는 `<프로필>/osweb`)
    osweb: Option<eve_osweb::OsWeb>,
    /// OS 엔진 탭의 웹뷰 (이 탭에는 크롬 엔진 페이지가 없다)
    os_views: HashMap<TabId, eve_osweb::OsView>,
    /// 보이는 웹뷰와 그 자리 (실제 픽셀). 바뀔 때만 웹뷰를 옮긴다
    os_shown: HashMap<TabId, eve_osweb::Rect>,
    /// 저작권 보호 영상 사이트를 자동으로 OS 엔진으로
    os_auto: bool,
    /// 글자를 고르면 검색 칩 (설정)
    pick_chip: bool,
    /// 끌어서 검색 (설정), 끄는 중인 것, 마우스 옆 칩
    drag_search: bool,
    drag_now: Option<dragsearch::DragNow>,
    drag_hint: Option<(String, egui::Pos2)>,
    /// 옆 패널에 고정한 웹 패널
    web_panels: Vec<eve_ui::side::WebPanelView>,
    /// 열려 있는 웹 패널 페이지 (웹 패널 번호, 페이지)
    side_page: Option<(usize, PageId)>,
    /// 웹 패널 페이지를 눌렀다: 키보드가 웹 패널로 간다
    panel_focus: bool,
    /// 마지막으로 받은 칩 신호 (페이지가 신호를 쏟아내도 탭을 마구 열지 않게)
    pick_last: Option<Instant>,
    /// 페이지 소식을 다 본 뒤 OS 엔진으로 바꿀 탭
    os_pending: Vec<TabId>,
    /// 요소를 고르는 중인 탭 (사이트 부스트)
    zapping: Option<TabId>,
    /// AI 정리 진행
    clean: boost::Clean,
    /// 읽기 모드인 탭 / 읽기 모드를 부탁하고 답을 기다리는 탭
    reading: HashSet<TabId>,
    reader_asked: HashSet<TabId>,
    /// 읽기 모드가 열리면 요약할 탭 / 요약 진행
    summary_after_open: HashSet<TabId>,
    /// AI 번역 진행
    tr: Option<reader::TrJob>,
    /// 번역 카드 (탭, 보일 것)
    tr_card: Option<(TabId, eve_ui::translate::TranslateView)>,
    /// AI로 번역해 둔 탭 ("번역 원래대로")
    translated: HashSet<TabId>,
    /// 열린 페이지 오른쪽 클릭 메뉴
    page_menu: Option<menu::PageMenu>,
    summary: Option<reader::SumJob>,
    /// 소리 내어 읽는 탭
    speaking: Option<TabId>,
    /// `EVE_DEBUG`: Eve 스크립트의 진단 메시지를 출력
    debug: bool,
    /// 연기 시험 (`--smoke`): 단계와 결과
    smoke: Option<Smoke>,
    /// 영상 측정: 이때까지 페이지가 끝났다고 알리지 않으면 실패
    video_until: Option<Instant>,
    /// 영상 측정의 결과 (0: 페이지가 끝남, 1: 시간 초과)
    video_code: Option<i32>,
    /// 창이 최대화됐는가 (크기가 바뀔 때만 OS에 묻는다)
    maximized: bool,
    /// 소리를 끈 탭
    muted: HashSet<TabId>,
    /// 전체 화면인 페이지 (창도 전체 화면, UI 없이 이 페이지만)
    fullscreen: Option<PageId>,
    /// 화면 속 화면 창
    pip: Option<pip::Pip>,
    /// 열 PiP: (탭, 페이지, 영상 자리, 페이지 크기). 다음 `about_to_wait`에서 창을 만든다
    pip_pending: Option<(TabId, PageId, [f32; 4], [f32; 2])>,
    /// 탭별 사이트 아이콘 텍스처 (잠든 탭도 마지막 아이콘을 쓴다)
    favicons: HashMap<TabId, (Arc<pages::Favicon>, egui::TextureHandle)>,
    /// 영상 측정 때 보이는 반복 루프 통계 (화면을 부른 수, 창을 다시 그린 수와 시간)
    loop_stats: LoopStats,
    palette: Palette,
    chrome: ChromeState,
    /// 지금 공간의 탭. 다른 공간의 탭은 `spaces[i].tabs`에 둔다
    tabs: Vec<Tab>,
    active: usize,
    spaces: Vec<Space>,
    cur_space: usize,
    backdrop: Option<Backdrop>,
    /// 지금 배경을 만든 재료 (같으면 다시 만들지 않는다)
    look_key: String,
    /// 지금 공간에 쓴 색 재료 (테마 내보내기에 쓴다)
    look_spec: Option<eve_theme::ThemeSpec>,
    history: Vec<HistoryView>,
    dir: Option<PathBuf>,
    /// 마지막으로 저장한 설정 (바뀌었을 때만 쓴다)
    saved: String,
    history_dirty: bool,
    /// 메모 (옆 패널)
    notes: Vec<crate::notes::Note>,
    /// 메모가 바뀐 때 (1초 뒤에 저장한다)
    notes_dirty: Option<Instant>,
    /// 메모 칸에 지금 페이지 메모만
    notes_only_page: bool,
    /// 웹 페이지 영역 (논리 픽셀)
    content: egui::Rect,
    /// 페이지 위에 떠 있는 UI
    covers: Vec<egui::Rect>,
    /// 보이게 해 둔 페이지 (나머지는 숨겨서 그리기를 멈춘다)
    shown: HashSet<PageId>,
    /// 페이지에 준 크기 (CSS 픽셀, 배율)
    sizes: HashMap<PageId, ((u32, u32), f32)>,
    /// 이번 프레임에 그린 웹 페이지 자리 (마우스를 보낼 곳). Peek가 열려 있으면 Peek만
    hits: Vec<(egui::Rect, PageId)>,
    tiles: Vec<TabId>,
    ratio: [f32; 2],
    /// 미리보기 페이지 (`Pages`에는 `PEEK_TAB`으로)
    peek: Option<PageId>,
    dash_ui: DashUi,
    // 수명 주기와 메모리
    life: Lifecycle,
    next_id: TabId,
    started: Instant,
    probes: HashMap<TabId, Probe>,
    last_tick: Instant,
    last_probe: Instant,
    /// Eve 전체 비공유 메모리 (OS가 잰 값)
    mem_total: u64,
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
    /// 포커스된 로그인 칸 (페이지, 그때 주소, 종류, 칸 자리)
    field_hint: Option<(PageId, String, FieldKind, [f32; 4])>,
    /// 새 비밀번호 칸에 제안할 강력한 비밀번호
    generated_pw: Option<String>,
    /// 비밀번호 칸이 있는 페이지 (페이지, 그때 주소)
    login_pages: HashMap<PageId, String>,
    /// 페이지 위의 마우스 커서
    page_cursor: CursorKind,
    /// 다운로드 목록 (기록은 프로필의 `downloads.txt`)
    dl: crate::downloads::Downloads,
    /// 다 받은 뒤 아직 패널을 열어 보지 않았다 (버튼에 점)
    dl_unseen: bool,
    /// 엔진이 저장하는 다운로드 폴더
    dl_dir: PathBuf,
    /// 창이 가려졌다 (OS가 알림)
    occluded: bool,
    /// 받은 페이지 화면 수 (연기 시험)
    frames_seen: u64,
    /// 연기 시험: 창 관리자가 없어 최소화할 수 없는 환경(Xvfb)에서 최소화를 흉내 낸다
    force_paused: bool,
    /// 잠깐 보이는 알림 (다운로드 끝 등)과 그 시각
    note: Option<(String, Instant)>,
    /// 설정 창이 열려 있으면 그 항목
    settings_open: Option<eve_ui::SettingsPage>,
    /// 지난번에 본 설정 항목 (다시 열 때)
    settings_page: eve_ui::SettingsPage,
    /// 마지막 마우스 누름 (시각, 자리, 단추, 몇 번째) — 더블클릭 판별
    last_click: Option<(Instant, PhysicalPosition<f64>, eve_engine::MouseButton, u8)>,
    cursor_pos: PhysicalPosition<f64>,
    modifiers: ModifiersState,
    resize_dir: Option<ResizeDirection>,
    ime_for_page: bool,
    title: String,
    /// AI 패널·에이전트
    ai: agent::Ai,
    /// 배경 그림을 창 전체에도 깐다 (끄면 새 탭 대시보드 안에만)
    window_wallpaper: bool,
    /// 화면 속 화면을 마지막으로 둔 자리 (Task 7에서 창을 열고 닫을 때 쓴다)
    pip_place: Option<settings::PipPlace>,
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
        proxy: EventLoopProxy<Wake>,
        url: Option<Url>,
        dir: Option<PathBuf>,
        mode: Mode,
    ) -> Result<Self, Box<dyn Error>> {
        let smoke = mode == Mode::Smoke;
        let attrs = Window::default_attributes()
            .with_title("Eve")
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(1280.0, 800.0))
            .with_min_inner_size(LogicalSize::new(640.0, 400.0))
            // 창 유리를 쓸 수 있으면 투명 창으로 만든다 (켜고 끄는 것은 실행 중에도 된다)
            .with_transparent(crate::glass::available());
        let window = Arc::new(event_loop.create_window(attrs.with_window_icon(window_icon()))?);
        let egui_ctx = egui::Context::default();
        let font = eve_ui::fonts::install(&egui_ctx);
        if font.is_none() {
            eprintln!("한글 글꼴을 찾지 못했습니다. UI의 한글이 보이지 않을 수 있습니다.");
        }
        let palette = Palette::default_dark();
        palette.apply(&egui_ctx);
        egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        window.set_ime_allowed(true);

        // wgpu: 창 표면을 만든다. 엔진의 GPU 화면도 같은 장치로 받는다 (복사 없이 그리려면 같은 장치여야 한다)
        let mut painter = pollster::block_on(egui_wgpu::winit::Painter::new(
            egui_ctx.clone(),
            {
                let mut c = egui_wgpu::WgpuConfiguration::default();
                c.surface.present_mode = present_mode();
                c
            },
            crate::glass::available(),
            egui_wgpu::RendererOptions::default(),
        ));
        pollster::block_on(painter.set_window(egui::ViewportId::ROOT, Some(window.clone())))
            .map_err(|e| format!("화면 장치를 준비하지 못했습니다: {e}"))?;
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &*window,
            Some(window.scale_factor() as f32),
            None,
            painter.max_texture_side(),
        );

        // egui가 다시 그려 달라고 하면 그 시각을 적어 두고, 바로 그려야 하면 이벤트 루프를 깨운다.
        // (예전에는 "언젠가 그려야 함"을 "지금 그려야 함"으로 다뤄 쉬지 않고 다시 그렸다)
        let repaint_at: Arc<Mutex<Option<Instant>>> = Arc::default();
        {
            let (at, proxy) = (repaint_at.clone(), Mutex::new(proxy.clone()));
            egui_ctx.set_request_repaint_callback(move |info| {
                let when = Instant::now() + info.delay.min(Duration::from_secs(3600));
                let mut g = at.lock().unwrap_or_else(|e| e.into_inner());
                if g.is_none_or(|t| when < t) {
                    *g = Some(when);
                }
                if info.delay.is_zero()
                    && let Ok(p) = proxy.lock()
                {
                    let _ = p.send_event(Wake);
                }
            });
        }

        // 크롬 엔진: 깨워 달라고 하면 시계에 적고 이벤트 루프를 깨운다
        let clock = PumpClock::new(PUMP_MAX_IDLE);
        let mut engine_cfg = engine_config(dir.as_deref());
        // 연기 시험은 사용자의 다운로드 폴더를 건드리지 않는다
        if smoke && let Some(d) = &dir {
            engine_cfg.download_dir = d.join("downloads");
        }
        let dl_dir = eve_engine::native_path(&engine_cfg.download_dir);
        let dl_history = dir
            .as_deref()
            .and_then(|d| settings::read(d, "downloads.txt"))
            .map(|t| crate::downloads::Downloads::from_text(&t))
            .unwrap_or_default();
        if no_sandbox() {
            engine_cfg.sandbox = false;
        } else if let Some(help) = crate::sandbox::check() {
            return Err(help.into());
        }
        let mut engine = {
            let (c, proxy) = (clock.clone(), Mutex::new(proxy.clone()));
            CefEngine::start(
                engine_cfg,
                Box::new(move |d| {
                    c.request(d);
                    if let Ok(p) = proxy.lock() {
                        let _ = p.send_event(Wake);
                    }
                }),
            )?
        };
        if let Some(rs) = painter.render_state() {
            engine.set_gpu(rs.device.clone(), rs.queue.clone());
        }
        let refresh = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).unwrap_or(60_000);
        let frames = FrameDriver::new(refresh as f64 / 1000.0);

        let saved_text = dir.as_deref().and_then(|d| settings::read(d, "settings.txt"));
        // 0.1.0(Servo)에서 넘어온 사용자: 쿠키·로그인은 엔진이 달라 옮겨 오지 못한다 → 처음 한 번 알린다
        let engine_notice = saved_text.is_some();
        let cfg = saved_text.map(|t| Settings::parse(&t)).unwrap_or_default();
        let history = dir
            .as_deref()
            .and_then(|d| settings::read(d, "history.tsv"))
            .map(|t| settings::parse_history(&t))
            .unwrap_or_default();
        let notes = dir
            .as_deref()
            .and_then(|d| settings::read(d, "notes.txt"))
            .map(|t| crate::notes::parse(&t))
            .unwrap_or_default();
        // 광고 차단: 캐시 → 받아 둔 목록 → 기본 목록. 목록이 오래됐으면 뒤에서 새로 받는다
        let mut shield = eve_shield::load(dir.as_deref());
        shield.enabled = cfg.shield;
        for h in &cfg.shield_allow {
            shield.set_allowed(h, true);
        }
        let shield = Arc::new(RwLock::new(shield));
        let blocked: Arc<Mutex<HashMap<PageId, u32>>> = Arc::default();
        // 위험한 사이트 확인이 먼저, 그다음 광고 차단
        let guard = guard::GuardState::load(dir.as_deref(), cfg.safe_browsing);
        let ads = hooks::shield_filter(shield.clone(), blocked.clone());
        let (gl, ga, go, gh) = (guard.list.clone(), guard.allowed.clone(), guard.on.clone(), guard.hits.clone());
        engine.set_request_filter(Arc::new(move |r: &eve_engine::RequestInfo| {
            hooks::guard_check(&gl, &ga, &go, &gh, r).unwrap_or_else(|| ads(r))
        }));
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
        let watch_logins = vault.is_some();
        let ai = agent::Ai::new(cfg.ai.clone(), cfg.ai_perms.clone(), dir.as_deref());
        let exts = ai.load_extensions();
        let mut chrome = ChromeState::default();
        chrome.layout = cfg.layout;
        chrome.sidebar_expanded = cfg.sidebar;
        chrome.focus = cfg.focus;
        chrome.glass = cfg.glass;
        // 옆 패널: 마지막 상태로
        if let Some(pane) = cfg.side {
            chrome.ai.open = true;
            chrome.ai.pane = pane;
        }
        // 꾸민 디자인 값 (모서리·글자·움직임·흐림 등)
        eve_ui::tokens::set_style(eve_ui::tokens::Style { glass: cfg.glass, ..cfg.style });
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
                        let mut tab = Tab::asleep(id, t.url.clone(), t.title.clone());
                        // OS 엔진 탭은 깨울 때 OS 엔진으로 (지원하지 않는 OS면 크롬 엔진으로)
                        tab.os_want = t.os;
                        tab.stack = t.stack.filter(|n| sp.stacks.iter().any(|s| s.0 == *n));
                        tab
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
                    mode: sp.mode,
                    accent: sp.accent,
                    hue: sp.hue,
                    spec: sp.spec,
                    glow: sp.glow.clone(),
                    stacks: sp
                        .stacks
                        .iter()
                        .map(|(id, name, collapsed)| eve_ui::chrome::StackView {
                            id: *id,
                            name: name.clone(),
                            collapsed: *collapsed,
                        })
                        .collect(),
                    layouts: sp.layouts.clone(),
                    ..Space::new(sp.name.clone(), sp.theme.clone())
                }
            })
            .collect();
        let now = Instant::now();
        let maximized = window.is_maximized();
        let mut b = Browser {
            repaint_at,
            window,
            painter,
            egui_ctx,
            egui_state,
            pages: Pages::new(engine),
            compose: Compose::default(),
            clock,
            frames,
            _timer: HighResTimer::new(),
            shield,
            blocked,
            sites: cfg.sites.clone(),
            web_dark: cfg.web_dark,
            watch_logins,
            exts,
            ext_host: eve_ext::Host::new(),
            ext_queue: std::collections::VecDeque::new(),
            ext_started: false,
            osweb: None,
            os_views: HashMap::new(),
            os_shown: HashMap::new(),
            os_auto: cfg.os_engine_auto,
            pick_chip: cfg.pick_chip,
            drag_search: cfg.drag_search,
            drag_now: None,
            drag_hint: None,
            web_panels: cfg.web_panels.clone(),
            side_page: None,
            panel_focus: false,
            pick_last: None,
            os_pending: vec![],
            zapping: None,
            clean: boost::Clean::Idle,
            reading: HashSet::new(),
            reader_asked: HashSet::new(),
            summary_after_open: HashSet::new(),
            tr: None,
            tr_card: None,
            translated: HashSet::new(),
            page_menu: None,
            summary: None,
            speaking: None,
            debug: std::env::var_os("EVE_DEBUG").is_some(),
            smoke: smoke.then(|| Smoke::new(url.as_ref().map(|u| u.to_string()).unwrap_or_default())),
            video_until: (mode == Mode::Video).then(|| Instant::now() + VIDEO_TIMEOUT),
            video_code: None,
            maximized,
            favicons: HashMap::new(),
            muted: HashSet::new(),
            fullscreen: None,
            pip: None,
            pip_pending: None,
            loop_stats: LoopStats::default(),
            palette,
            chrome,
            tabs: Vec::new(),
            active: 0,
            spaces,
            cur_space: usize::MAX,
            backdrop: None,
            look_key: String::new(),
            look_spec: None,
            history_dirty: false,
            notes,
            notes_dirty: None,
            notes_only_page: false,
            history,
            dir,
            saved: String::new(),
            content: egui::Rect::NOTHING,
            covers: Vec::new(),
            shown: HashSet::new(),
            sizes: HashMap::new(),
            hits: Vec::new(),
            tiles: Vec::new(),
            ratio: [0.5, 0.5],
            peek: None,
            dash_ui: DashUi::default(),
            life,
            next_id,
            started: now,
            probes: HashMap::new(),
            last_tick: now,
            last_probe: now,
            mem_total: 0,
            show_memory: cfg.show_memory,
            sleep_after_min: cfg.sleep_after_min,
            archive_after_h: cfg.archive_after_h,
            budget_mb: cfg.budget_mb,
            budget: budget_bytes(cfg.budget_mb),
            trim_at: None,
            guard,
            shield_update,
            vault,
            pending_login: None,
            login_declined: HashSet::new(),
            never_save: cfg.never_save.clone(),
            field_hint: None,
            generated_pw: None,
            login_pages: HashMap::new(),
            page_cursor: CursorKind::Default,
            dl: dl_history,
            dl_unseen: false,
            dl_dir,
            note: None,
            settings_open: None,
            settings_page: eve_ui::SettingsPage::Look,
            occluded: false,
            frames_seen: 0,
            force_paused: false,
            last_click: None,
            cursor_pos: PhysicalPosition::new(0.0, 0.0),
            modifiers: ModifiersState::empty(),
            resize_dir: None,
            ime_for_page: true,
            title: String::new(),
            ai,
            window_wallpaper: cfg.window_wallpaper,
            pip_place: cfg.pip,
            glass_ok: false,
            desk: None,
            desk_rx: None,
            upd: update::Updater::new(cfg.update_check, cfg.update_last, cfg.update_skip.clone()),
        };
        b.update_on_start();
        if engine_notice && !cfg.engine_notice_shown && b.upd.card.is_none() {
            b.upd.card = Some(eve_ui::info::InfoCard {
                title: "Eve가 크롬 엔진으로 바뀌었습니다".into(),
                body:
                    "더 많은 사이트가 제대로 열리고 영상이 부드러워졌습니다. 탭·즐겨찾기·비밀번호·설정은 그대로이고, \
                       사이트 로그인만 한 번 다시 해 주세요."
                        .into(),
                buttons: vec![eve_ui::info::InfoButton {
                    label: "확인".into(),
                    command: Command::InfoClose,
                    primary: true,
                }],
                busy: false,
            });
        }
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
        let repaint = self.egui_ctx.clone();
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
                self.desk = Some(eve_ui::backdrop::Desk::new(&self.egui_ctx, &img, monitor));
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

    /// 탭에 새 페이지를 연다 (보일 때까지 숨김). 크기는 지금 콘텐츠 영역 (아직 안 그렸으면 창 크기)
    fn open_page(&mut self, tab: TabId, url: &str) -> PageId {
        if let Some(old) = self.pages.page(tab) {
            self.forget(old);
        }
        let scale = self.scale();
        let size = if self.content.is_positive() {
            compose::page_size(self.content, scale)
        } else {
            let s = self.window.inner_size().to_logical::<f32>(scale as f64);
            eve_engine::clamp_size(s.width as u32, s.height as u32)
        };
        let p = self.pages.open(tab, url, size, scale);
        self.pages.engine.set_visible(p, false);
        if let Some(dark) = hooks::dark_for_url(url, self.web_dark, &self.sites) {
            self.pages.engine.set_dark(p, dark);
        }
        // 소리를 끈 탭은 다시 열어도 (깨워도) 끈 채로
        if self.muted.contains(&tab) {
            self.pages.engine.set_muted(p, true);
        }
        self.sizes.insert(p, (size, scale));
        p
    }

    /// 페이지를 놓아 준다 (닫거나 재울 때): 텍스처·크기·차단 수
    fn forget(&mut self, page: PageId) {
        self.shown.remove(&page);
        self.sizes.remove(&page);
        if let Some(id) = self.compose.forget(page)
            && let Some(rs) = self.painter.render_state()
        {
            rs.renderer.write().free_texture(&id);
        }
        if let Ok(mut b) = self.blocked.lock() {
            b.remove(&page);
        }
    }

    /// 탭의 페이지를 닫는다
    fn close_page_of(&mut self, tab: TabId) {
        if let Some(p) = self.pages.page(tab) {
            self.forget(p);
        }
        self.pages.close(tab);
    }

    fn focus_page(&mut self, page: Option<PageId>, focused: bool) {
        if let Some(p) = page {
            self.pages.engine.send_input(p, InputEvent::Focus(focused));
        }
    }

    /// 페이지에서 스크립트를 실행한다 (결과는 쓰지 않는다)
    /// 영상 조작: 활성 탭의 영상에 스크립트를 보내고 결과 글을 상태 줄에 (`Reply::Media`)
    fn run_media(&mut self, cmd: crate::media::MediaCommand) {
        match crate::media::script(&cmd) {
            Some(js) => {
                let tab = self.tabs[self.active].id;
                self.pages.eval(tab, &js, Reply::Media);
            }
            None => self.toggle_pip(),
        }
    }

    /// 화면 속 화면: 열려 있으면 닫고, 아니면 지금 탭의 영상 자리를 물어 연다 (답은 `Reply::PipRect`)
    fn toggle_pip(&mut self) {
        if self.pip.is_some() {
            self.close_pip();
            return;
        }
        let Some(t) = self.tabs.get(self.active) else { return };
        let tab = t.id;
        if self.pages.page(tab).is_none() {
            return;
        }
        self.pages.eval(tab, crate::media::VIDEO_RECT_JS, Reply::PipRect { tab, open: true });
    }

    fn close_pip(&mut self) {
        self.pip_pending = None;
        let Some(p) = self.pip.take() else { return };
        if let Some(at) = p.place_now() {
            self.pip_place = Some(at);
        }
        p.close(&mut self.painter);
        self.window.request_redraw();
    }

    /// 영상 자리 답: 열려고 물었으면 열 준비, 열린 창이면 자리만 고친다
    fn on_pip_rect(&mut self, tab: TabId, open: bool, text: &str) {
        let got = pip::parse_video_rect(text);
        if !open {
            if let (Some(p), Some((rect, size))) = (self.pip.as_mut(), got)
                && p.tab == tab
            {
                p.set_rect(rect, size);
            }
            return;
        }
        match (got, self.pages.page(tab)) {
            (Some((rect, size)), Some(page)) if self.pip.is_none() => {
                self.pip_pending = Some((tab, page, rect, size));
            }
            (None, _) => self.note = Some(("이 탭에는 영상이 없습니다".into(), Instant::now())),
            _ => {}
        }
    }

    /// 열 PiP가 있으면 창을 만든다 (메인 창이 있는 모니터에)
    fn open_pending_pip(&mut self, event_loop: &ActiveEventLoop) {
        let Some((tab, page, rect, size)) = self.pip_pending.take() else { return };
        let monitor = self
            .window
            .current_monitor()
            .map(|m| (m.position().x, m.position().y, m.size().width, m.size().height))
            .unwrap_or((0, 0, 1920, 1080));
        match pip::Pip::open(event_loop, &mut self.painter, tab, page, rect, size, self.pip_place, monitor) {
            Ok(p) => {
                self.pip_place = p.place_now().or(self.pip_place);
                self.pip = Some(p);
                // 이 페이지는 이제 다른 탭으로 가도 보이는 페이지로 남는다
                self.frames.activity(Instant::now());
            }
            Err(e) => self.note = Some((format!("화면 속 화면을 열지 못했습니다: {e}"), Instant::now())),
        }
    }

    fn on_pip_event(&mut self, event: &WindowEvent) {
        let Some(p) = self.pip.as_mut() else { return };
        match p.on_event(&mut self.painter, event) {
            pip::PipAction::None => {}
            pip::PipAction::Close => self.close_pip(),
            pip::PipAction::GoBack => {
                let tab = p.tab;
                self.close_pip();
                self.go_to_tab(tab);
            }
            pip::PipAction::TogglePlay => {
                let tab = p.tab;
                if let Some(js) = crate::media::script(&crate::media::MediaCommand::TogglePlay) {
                    self.pages.eval(tab, &js, Reply::Media);
                }
            }
            pip::PipAction::Placed(at) => self.pip_place = Some(at),
            pip::PipAction::Redraw => {
                let tex = self.compose.texture(p.page).map(|(id, _)| id);
                p.paint(&mut self.painter, tex);
            }
        }
    }

    /// PiP의 탭이 닫히거나 잠들었으면 닫고, 2초마다 영상 자리를 다시 묻는다 (스크롤을 따라가게)
    fn pip_tick(&mut self) {
        let Some(p) = self.pip.as_ref() else { return };
        let (tab, page) = (p.tab, p.page);
        let open: Vec<TabId> =
            self.tabs.iter().chain(self.spaces.iter().flat_map(|s| s.tabs.iter())).map(|t| t.id).collect();
        if pip::pip_should_close(Some(tab), &open) || self.pages.page(tab) != Some(page) {
            self.close_pip();
            return;
        }
        if p.rect_asked.elapsed() >= pip::RECT_EVERY {
            if let Some(p) = self.pip.as_mut() {
                p.rect_asked = Instant::now();
            }
            self.pages.eval(tab, crate::media::VIDEO_RECT_JS, Reply::PipRect { tab, open: false });
        }
    }

    /// 어느 공간에 있든 그 탭으로 간다
    fn go_to_tab(&mut self, tab: TabId) {
        if let Some(s) = self.spaces.iter().position(|sp| sp.tabs.iter().any(|t| t.id == tab)) {
            self.switch_space(s);
        }
        if let Some(i) = self.index_of(tab) {
            self.activate(i);
        }
        self.window.focus_window();
        self.window.request_redraw();
    }

    fn run_js(&mut self, page: Option<PageId>, js: &str) {
        if let Some(p) = page {
            self.pages.engine.eval(p, js);
        }
    }

    /// 페이지의 주소 (탭이든 Peek든)
    fn page_url(&self, page: PageId) -> Option<String> {
        self.pages.tab_of(page).and_then(|t| self.pages.state(t)).map(|s| s.url.clone())
    }

    fn alloc_id(&mut self) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// 깨어 있는 새 탭 (목록에는 아직 넣지 않는다)
    fn make_tab(&mut self, url: Url) -> Tab {
        let id = self.alloc_id();
        let page = self.open_page(id, url.as_str());
        let now = self.now();
        self.life.open(id, now);
        let mut t = Tab::awake(id, page);
        t.url = url.to_string();
        t
    }

    fn new_tab(&mut self, url: Url) {
        let tab = self.make_tab(url);
        let id = tab.id;
        self.tabs.push(tab);
        self.activate(self.tabs.len() - 1);
        self.ext_tab_created(id);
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

    fn active_page(&self) -> Option<PageId> {
        self.tabs.get(self.active).and_then(|t| t.page)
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
        let pip_page = self.pip.as_ref().map(|x| x.page);
        let pages: Vec<PageId> = self.tabs.iter().filter_map(|t| t.page).collect();
        for p in pages {
            self.focus_page(Some(p), false);
            if Some(p) != pip_page && self.shown.remove(&p) {
                self.pages.engine.set_visible(p, false);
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
            self.close_page_of(t.id);
        }
        self.spaces.remove(self.cur_space);
        // AI 테마 미리보기의 원래 모양: 닫은 공간 것이면 버리고, 뒤 공간이면 번호를 당긴다
        match &mut self.ai.theme_backup {
            Some((at, _)) if *at == self.cur_space => {
                self.ai.theme_backup = None;
                self.ai.theme_state = eve_ui::AiThemeState::Idle;
            }
            Some((at, _)) if *at > self.cur_space => *at -= 1,
            _ => {}
        }
        let next = self.cur_space.saturating_sub(1);
        self.enter_space(next);
    }

    /// 지금 공간의 배경과 색을 맞춘다 (바뀐 경우만)
    fn refresh_look(&mut self) {
        let src = self.spaces[self.cur_space].look_src();
        let blur = eve_ui::tokens::style().blur;
        let key = format!("{src:?}|{blur}");
        if key == self.look_key {
            return;
        }
        match look::build(&self.egui_ctx, &src, blur as f32) {
            Ok((pal, bd, spec)) => {
                self.look_spec = Some(spec);
                self.palette = pal;
                pal.apply(&self.egui_ctx);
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
                // AI 테마를 미리 보는 중이면 원래 모양을 저장한다 ("적용"해야 저장)
                let backup = self.ai.theme_backup.as_ref().filter(|(at, _)| *at == i).map(|(_, b)| b);
                let look = backup.cloned().unwrap_or_else(|| sp.look_src());
                SpaceCfg {
                    name: sp.name.clone(),
                    theme: look.theme,
                    file: look.file,
                    active,
                    tabs: kept
                        .iter()
                        .map(|t| SavedTab { os: t.os_want, stack: t.stack, ..SavedTab::new(&t.url, &t.title) })
                        .collect(),
                    stacks: sp
                        .stacks
                        .iter()
                        .filter(|s| kept.iter().any(|t| t.stack == Some(s.id)))
                        .map(|s| (s.id, s.name.clone(), s.collapsed))
                        .collect(),
                    archive: sp.archive.clone(),
                    layouts: sp.layouts.clone(),
                    dash: sp.dash.clone(),
                    tiles: if tiles.len() >= 2 { tiles } else { Vec::new() },
                    ratio,
                    mode: look.mode,
                    accent: look.accent,
                    hue: look.hue,
                    spec: look.spec,
                    glow: look.glow,
                }
            })
            .collect();
        Settings {
            layout: self.chrome.layout,
            sidebar: self.chrome.sidebar_expanded,
            focus: self.chrome.focus,
            glass: self.chrome.glass,
            style: eve_ui::tokens::Style { glass: self.chrome.glass, ..eve_ui::tokens::style() },
            spaces,
            active_space: self.cur_space,
            show_memory: self.show_memory,
            sleep_after_min: self.sleep_after_min,
            archive_after_h: self.archive_after_h,
            budget_mb: self.budget_mb,
            shield: self.shield.read().map(|s| s.enabled).unwrap_or(true),
            shield_allow: self.shield.read().map(|s| s.allowed_sites().cloned().collect()).unwrap_or_default(),
            sites: self.sites.clone(),
            web_dark: self.web_dark,
            never_save: self.never_save.clone(),
            ai: self.ai.cfg.clone(),
            ai_perms: self.ai.perms.clone(),
            controls_right: self.chrome.controls == eve_ui::ControlsSide::Right,
            engine_notice_shown: true,
            update_check: self.upd.check,
            update_last: self.upd.last,
            update_skip: self.upd.skip.clone(),
            os_engine_auto: self.os_auto,
            pick_chip: self.pick_chip,
            drag_search: self.drag_search,
            safe_browsing: self.safe_browsing(),
            web_panels: self.web_panels.clone(),
            side: self.chrome.ai.open.then_some(self.chrome.ai.pane),
            window_wallpaper: self.window_wallpaper,
            pip: self.pip_place,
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
        self.save_notes(false);
        if self.history_dirty {
            if let Err(e) = settings::write(&dir, "history.tsv", &settings::history_text(&self.history)) {
                eprintln!("기록을 저장하지 못했습니다: {e}");
            }
            self.history_dirty = false;
        }
    }

    /// 메모 저장: 바뀐 지 1초가 지났거나 `now`면 (창을 닫을 때)
    fn save_notes(&mut self, now: bool) {
        let Some(at) = self.notes_dirty else { return };
        if !now && at.elapsed() < Duration::from_secs(1) {
            self.egui_ctx.request_repaint_after(Duration::from_millis(1_050));
            return;
        }
        let Some(dir) = self.dir.clone() else { return };
        match settings::write(&dir, "notes.txt", &crate::notes::to_text(&self.notes)) {
            Ok(()) => self.notes_dirty = None,
            Err(e) => eprintln!("메모를 저장하지 못했습니다: {e}"),
        }
    }

    /// 메모를 더한다 (지금 페이지가 웹·파일 페이지면 주소·제목을 붙인다)
    fn add_note(&mut self, text: &str) -> bool {
        let (url, title) = match self.tabs.get(self.active) {
            Some(t) if ["http://", "https://", "file://"].iter().any(|p| t.url.starts_with(p)) => {
                (t.url.clone(), t.title.clone())
            }
            _ => (String::new(), String::new()),
        };
        let added = crate::notes::add(&mut self.notes, text, &url, &title, unix_now() as i64).is_some();
        if added {
            self.notes_dirty = Some(Instant::now());
        }
        added
    }

    /// 메모 칸에 그릴 것
    fn notes_view(&self) -> eve_ui::notes::NotesView {
        let page = self.tabs.get(self.active).map(|t| t.url.clone()).unwrap_or_default();
        let page_ok = ["http://", "https://", "file://"].iter().any(|p| page.starts_with(p));
        let only = self.notes_only_page && page_ok;
        let now = unix_now() as i64;
        let notes = crate::notes::visible(&self.notes, only.then_some(page.as_str()))
            .into_iter()
            .map(|n| eve_ui::notes::NoteView {
                id: n.id,
                text: n.text.clone(),
                source: if !n.title.trim().is_empty() {
                    n.title.trim().to_string()
                } else if !n.url.is_empty() {
                    eve_ui::chrome::short_url(&n.url)
                } else {
                    String::new()
                },
                has_url: !n.url.is_empty(),
                when: crate::notes::ago(now, n.at),
            })
            .collect();
        let page_count = if page_ok { crate::notes::visible(&self.notes, Some(&page)).len() } else { 0 };
        eve_ui::notes::NotesView { notes, only_page: only, page_count, page_ok }
    }

    /// 탭을 바꾼다. 잠든 탭이면 깨운다. 떠나는 탭은 마지막 화면을 썸네일로 남긴다.
    /// 보이기·숨기기는 그릴 때 `sync_visibility`가 맞춘다.
    fn activate(&mut self, index: usize) {
        if self.tabs.is_empty() {
            return;
        }
        let index = index.min(self.tabs.len() - 1);
        if index != self.active {
            self.page_menu_gone(None);
            self.zap_end();
            self.clean_left(None);
            self.speak_stop();
            self.capture_thumb(self.active);
            let leaving = self.tabs.get(self.active).and_then(|t| t.page);
            self.focus_page(leaving, false);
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
        let focus = !self.chrome.address_open() && self.peek.is_none();
        self.focus_page(self.tabs[index].page, focus);
        self.focus_life();
        self.window.request_redraw();
    }

    /// 잠든 탭을 깨운다: 다시 불러오고, 다 불러올 때까지 썸네일을 덮어 보여 준다
    fn wake(&mut self, i: usize) {
        if self.wake_os(i) {
            return;
        }
        let (id, url) = (self.tabs[i].id, self.tabs[i].url_or_blank());
        let page = self.open_page(id, &url);
        let t = &mut self.tabs[i];
        t.waking = t.thumb.is_some() || t.scroll != (0, 0);
        t.page = Some(page);
    }

    /// 새로고침 (단추·Ctrl+R·F5 모두): 위험 경고를 닫고, 멈춘 탭은 새로 열고, OS 엔진 탭은 그 엔진으로
    fn reload_active(&mut self) {
        self.guard_reloaded();
        if self.tabs.get(self.active).and_then(|t| self.pages.state(t.id)).is_some_and(|s| s.crashed) {
            self.reload_crashed();
        } else if let Some(v) = self.active_os() {
            v.reload();
        } else if let Some(p) = self.active_page() {
            self.pages.engine.reload(p);
        }
    }

    /// 멈춘 탭: 죽은 페이지를 닫고 같은 주소로 새로 연다 (멈춘 페이지는 다시 불러오기로 살아나지 않을 수 있다)
    fn reload_crashed(&mut self) {
        let Some(t) = self.tabs.get(self.active) else { return };
        let id = t.id;
        let url =
            self.pages.state(id).map(|s| s.url.clone()).filter(|u| !u.is_empty()).unwrap_or_else(|| t.url_or_blank());
        let page = self.open_page(id, &url);
        self.tabs[self.active].page = Some(page);
        self.focus_page(Some(page), true);
        self.window.request_redraw();
    }

    /// 탭을 재운다: 웹뷰를 내리고 주소·제목·썸네일·스크롤 위치만 남긴다. 지금 보이는 탭은 재우지 않는다
    fn sleep_tab(&mut self, id: TabId) -> bool {
        if self.visible_ids().contains(&id) && self.index_of(id).is_some() {
            return false;
        }
        let state = self.pages.state(id).cloned();
        let Some(t) = self.tab_mut(id) else { return false };
        if t.page.take().is_none() {
            return false;
        }
        if let Some(s) = &state {
            t.refresh_from(s);
        }
        t.scroll = t.guard.scroll;
        t.waking = false;
        t.thumb_tex = None;
        // 페이지를 닫는다. 그 사이트의 다른 페이지가 없으면 렌더러 프로세스도 끝난다
        self.close_page_of(id);
        self.life.set_state(id, TabState::Asleep);
        self.trim_at = Some(Instant::now() + Duration::from_secs(3));
        true
    }

    /// 오래 잠든 탭을 보관함으로 (탭 목록에서 뺀다)
    fn archive_tab(&mut self, id: TabId) {
        let at = unix_now();
        let mut closed = None;
        let push = |archive: &mut Vec<SavedTab>, t: &Tab| {
            if let Some(a) = t.archived(at) {
                archive.push(a);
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
            // OS 엔진 웹뷰도 닫는다 (보관한 탭의 웹뷰가 뒤에 남지 않게)
            self.os_views.remove(&t.id);
            self.tiles.retain(|x| *x != id);
            if self.tiles.len() < 2 {
                self.tiles.clear();
            }
            self.close_page_of(t.id);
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
                    closed = Some(t.id);
                    break;
                }
            }
        }
        if let Some(t) = closed {
            self.close_page_of(t);
        }
        self.life.close(id);
    }

    /// 떠나는 탭의 마지막 화면을 작은 JPEG로 남긴다 (숨긴 페이지는 다시 그려지지 않으므로 지금 찍어 둔다)
    fn capture_thumb(&mut self, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        let Some(page) = t.page else { return };
        if t.is_blank() || t.waking || !self.shown.contains(&page) {
            return;
        }
        let rs = self.painter.render_state();
        let gpu = rs.as_ref().map(|r| (&r.device, &r.queue));
        if let Some(img) = self.compose.snapshot(page, gpu)
            && let Some(jpg) = tabs::encode_thumb(&img)
        {
            let t = &mut self.tabs[i];
            t.thumb = Some(jpg);
            t.thumb_tex = None;
        }
    }

    /// 수명 주기가 정한 상태 변화를 실제 페이지에 적용한다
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
                // 동결·압축: 다음 단계(설계 1의 4단계 수명 주기)에서
                _ => {}
            }
        }
        if slept > 0 {
            self.window.request_redraw();
        }
    }

    /// 몇 초마다: 보호 조건 반영, 수명 주기, 예산, 메모리 보고서
    /// 페이지가 보낸 로그인 신호 처리
    fn absorb_logins(&mut self, signals: Vec<(PageId, String, LoginSignal)>) {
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
        self.guard_tick();
        if let Some(rx) = &self.shield_update
            && let Ok(result) = rx.try_recv()
        {
            self.shield_update = None;
            match result {
                Ok(n) => {
                    // 새 엔진으로 바꾸되 켬/끔과 허용 사이트는 그대로
                    let mut fresh = eve_shield::load(self.dir.as_deref());
                    if let Ok(mut sh) = self.shield.write() {
                        fresh.enabled = sh.enabled;
                        for h in sh.allowed_sites() {
                            fresh.set_allowed(h, true);
                        }
                        *sh = fresh;
                    }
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
        if now.duration_since(self.last_tick) < TICK {
            return;
        }
        self.last_tick = now;
        let probes: Vec<(TabId, Probe)> = self.probes.iter().map(|(k, v)| (*k, *v)).collect();
        for (id, p) in probes {
            if let Some(t) = self.tab_mut(id) {
                t.guard = p;
            }
            let state = self.pages.state(id).cloned().unwrap_or_default();
            // 화면 속 화면의 탭은 재우지 않는다
            let pinned = self.pip.as_ref().is_some_and(|x| x.tab == id);
            self.life.set_guards(id, tabs::guards_of(&state, &p, pinned));
        }
        let ticked = self.life.tick(self.now());
        self.apply_transitions(ticked);
        if let Ok(tree) = eve_memory::measure_tree(std::process::id()) {
            self.mem_total = tree.total_private();
            if self.mem_total > self.budget {
                for t in self.life.tabs().to_vec() {
                    let bytes = self.probes.get(&t.id).map_or(0, |p| p.heap);
                    self.life.set_memory(t.id, bytes);
                }
                let reclaimed = self.life.reclaim(self.mem_total, self.budget);
                self.apply_transitions(reclaimed);
            }
        }
    }

    /// 깨어 있는 페이지에 소리 재생·입력 중인지와 스크롤 위치·JS 메모리를 물어본다 (답은 나중에 온다)
    fn probe_pages(&mut self) {
        let all: Vec<TabId> = self
            .tabs
            .iter()
            .chain(self.spaces.iter().flat_map(|s| s.tabs.iter()))
            .filter(|t| t.page.is_some() && !t.is_blank())
            .map(|t| t.id)
            .collect();
        for id in all {
            self.pages.eval(id, tabs::PROBE_JS, Reply::Probe(id));
        }
    }

    /// 이번 프레임에 보이는 페이지만 보이게, 나머지는 숨긴다 (바뀐 것만). 보이는 페이지는 크기를 맞춘다
    fn sync_visibility(&mut self, visible: &[(PageId, egui::Rect)]) {
        let pip_page = self.pip.as_ref().map(|x| x.page);
        let all: Vec<PageId> = self.tabs.iter().filter_map(|t| t.page).chain(self.peek).chain(pip_page).collect();
        let mut keep: Vec<PageId> = visible.iter().map(|(p, _)| *p).collect();
        pip::keep_shown(self.pip.as_ref(), &mut keep);
        let scale = self.scale();
        for p in all {
            let rect = visible.iter().find(|(v, _)| *v == p).map(|(_, r)| *r);
            if let Some(r) = rect {
                let want = (compose::page_size(r, scale), scale);
                if self.sizes.get(&p) != Some(&want) {
                    self.sizes.insert(p, want);
                    self.pages.engine.resize(p, want.0, scale);
                }
            }
            let on = keep.contains(&p);
            if on && self.shown.insert(p) {
                self.pages.engine.set_visible(p, true);
            } else if !on && self.shown.remove(&p) {
                self.pages.engine.set_visible(p, false);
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
        self.close_page_of(gone.id);
        self.os_views.remove(&gone.id);
        self.os_shown.remove(&gone.id);
        self.ext_event(None, eve_ext::Event::TabClosed(gone.id));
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
        !self.egui_ctx.memory(|m| m.focused().is_some())
            // 메뉴가 떠 있으면 키보드는 메뉴로 (↑↓·Enter·Esc)
            && self.page_menu.is_none()
            && !self.chrome.more_open
            && !self.chrome.address_open()
            // 위험 경고 중인 탭은 키를 받지 않는다 (Enter·Esc는 경고 카드의 돌아가기)
            && !(self.danger_view().is_some() && self.key_target() == self.active_page())
    }

    /// 포인터 아래의 웹 페이지와 그 자리 (팔레트·떠 있는 UI 위면 없음)
    fn page_at(&self, p: PhysicalPosition<f64>) -> Option<(PageId, egui::Rect)> {
        let s = self.scale();
        let q = egui::pos2(p.x as f32 / s, p.y as f32 / s);
        if self.chrome.address_open() || (self.peek.is_none() && self.covers.iter().any(|c| c.contains(q))) {
            return None;
        }
        self.hits.iter().find(|(r, _)| r.contains(q)).map(|(r, w)| (*w, *r))
    }

    /// 키보드가 갈 페이지: Peek가 열려 있으면 Peek
    fn key_target(&self) -> Option<PageId> {
        side::key_target(self.panel_focus, self.side_page_id(), self.peek, self.active_page())
    }

    fn on_window_event(&mut self, event: WindowEvent) -> Flow {
        let egui_resp = self.egui_state.on_window_event(&self.window, &event);
        // egui는 그리기 이벤트에도 "다시 그려야 함"이라고 답한다. 그대로 따르면 쉬지 않고 다시 그리게 된다
        // (1단계부터 있던 버그: 가만히 있어도 초당 약 90번 그렸다). 애니메이션은 egui의 예약이 맡는다
        if egui_resp.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            self.window.request_redraw();
        }
        let scale = self.scale();
        let mods = input::mods_of(self.modifiers);
        match event {
            WindowEvent::CloseRequested => return Flow::Exit,
            WindowEvent::RedrawRequested => {
                let t = Instant::now();
                let flow = self.redraw();
                self.loop_stats.redraw(t.elapsed());
                return flow;
            }
            // 창 유리: 창을 옮기면 카드 안에 비치는 바탕화면 자리도 바뀐다
            WindowEvent::Moved(_) if self.chrome.glass && self.desk.is_some() => self.window.request_redraw(),
            WindowEvent::Moved(_) => {
                // 다른 모니터로 옮기면 그 주사율로
                if let Some(hz) = self.window.current_monitor().and_then(|m| m.refresh_rate_millihertz()) {
                    self.frames.set_refresh(hz as f64 / 1000.0);
                }
            }
            WindowEvent::Resized(size) => {
                // 최대화는 크기가 바뀔 때만 바뀐다. macOS는 이 확인 한 번에 17~34ms가 걸려 매 화면·커서 이동마다 부르면
                // 앱이 멈칫했다 (영상 측정: 창 그리기 시간의 대부분)
                self.maximized = self.window.is_maximized();
                if let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) {
                    self.painter.on_window_resized(egui::ViewportId::ROOT, w, h);
                }
                self.window.request_redraw();
            }
            WindowEvent::Occluded(hidden) => {
                self.occluded = hidden;
                if !hidden {
                    self.window.request_redraw();
                }
            }
            // 배율이 바뀌면 그릴 때 모든 페이지 크기·배율을 다시 맞춘다
            WindowEvent::ScaleFactorChanged { .. } => {
                self.sizes.clear();
                self.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::DroppedFile(path) => {
                self.dropped_file(&path);
                self.window.request_redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = position;
                self.update_resize_edge();
                if self.drag_now.is_some() {
                    self.update_drag_hint();
                }
                if self.resize_dir.is_none()
                    && let Some((p, rect)) = self.page_at(position)
                {
                    let (x, y) = input::to_css(position, rect, scale);
                    self.pages.engine.send_input(p, InputEvent::MouseMove { x, y, mods });
                    self.frames.activity(Instant::now());
                }
            }
            // 끄는 중에 마우스가 창을 나가거나 창이 포커스를 잃으면 떼기가 오지 않는다: 끌기를 끝낸다
            WindowEvent::Focused(false) => {
                self.drag_released_on(None);
                // 다른 창으로 가면 탭 끌기도 그친다 (돌아왔을 때 끌기가 남지 않게)
                self.chrome.cancel_drag();
                self.window.request_redraw();
            }
            WindowEvent::CursorLeft { .. } => {
                self.drag_released_on(None);
                for p in self.hits.iter().map(|(_, p)| *p).collect::<Vec<_>>() {
                    self.pages.engine.send_input(p, InputEvent::MouseLeave);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                // Eve의 UI를 눌렀다 (OS 웹뷰 안을 누르면 이 창으로 오지 않는다): 키보드를 Eve로
                if down {
                    self.os_release_keys();
                }
                if down
                    && button == winit::event::MouseButton::Left
                    && let Some(dir) = self.resize_dir
                {
                    let _ = self.window.drag_resize_window(dir);
                    return Flow::Continue;
                }
                // 마우스 옆 단추: 뒤로·앞으로 (누른 페이지, 페이지 밖이면 지금 탭)
                if down
                    && matches!(button, winit::event::MouseButton::Back | winit::event::MouseButton::Forward)
                    && self.page_menu.is_none()
                {
                    let p = self.page_at(self.cursor_pos).map(|(p, _)| p).or_else(|| self.key_target());
                    if let Some(p) = p {
                        if button == winit::event::MouseButton::Back {
                            self.pages.engine.back(p);
                        } else {
                            self.pages.engine.forward(p);
                        }
                    }
                    return Flow::Continue;
                }
                if !down && button == winit::event::MouseButton::Left {
                    let target = self.page_at(self.cursor_pos).map(|(p, _)| p);
                    self.drag_released_on(target);
                }
                if let Some((p, rect)) = self.page_at(self.cursor_pos) {
                    if down {
                        // 페이지를 누르면 키보드도 페이지로 간다. 타일이면 그 칸이 포커스
                        self.egui_ctx.memory_mut(|m| {
                            if let Some(id) = m.focused() {
                                m.surrender_focus(id);
                            }
                        });
                        if let Some(i) = self.tabs.iter().position(|t| t.page == Some(p))
                            && i != self.active
                        {
                            self.activate(i);
                        }
                        // 웹 패널과 본 페이지 사이에서 키보드 포커스를 옮긴다
                        let to_panel = self.side_page_id() == Some(p);
                        if to_panel != self.panel_focus {
                            let other = if to_panel { self.key_target() } else { self.side_page_id() };
                            self.focus_page(other, false);
                            self.panel_focus = to_panel;
                        }
                        self.focus_page(Some(p), true);
                    }
                    let Some(button) = map_mouse_button(button) else { return Flow::Continue };
                    let clicks = self.click_count(button, down);
                    let (x, y) = input::to_css(self.cursor_pos, rect, scale);
                    self.pages.engine.send_input(p, InputEvent::MouseButton { x, y, button, down, clicks, mods });
                    self.frames.activity(Instant::now());
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some((p, rect)) = self.page_at(self.cursor_pos) {
                    let (x, y) = input::to_css(self.cursor_pos, rect, scale);
                    let (dx, dy) = input::wheel(delta, scale);
                    self.pages.engine.send_input(p, InputEvent::Wheel { x, y, dx, dy, mods });
                    self.frames.activity(Instant::now());
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed
                    && let Some(flow) = self.shortcut(&event)
                {
                    return flow;
                }
                if self.page_has_keyboard()
                    && let Some(p) = self.key_target()
                {
                    for ev in input::key_events_of(&event, mods) {
                        self.pages.engine.send_input(p, ev);
                    }
                    self.frames.activity(Instant::now());
                }
            }
            WindowEvent::Ime(ime) => {
                if self.page_has_keyboard()
                    && let Some(p) = self.key_target()
                    && let Some(ev) = input::ime(&ime)
                {
                    self.pages.engine.send_input(p, ev);
                    self.frames.activity(Instant::now());
                }
            }
            _ => {}
        }
        Flow::Continue
    }

    /// 같은 단추를 0.5초 안에 같은 자리에서 다시 누르면 두 번·세 번 누름 (크롬이 더블클릭·단어 선택에 쓴다)
    fn click_count(&mut self, button: eve_engine::MouseButton, down: bool) -> u8 {
        let now = Instant::now();
        let pos = self.cursor_pos;
        let near = |q: PhysicalPosition<f64>| (q.x - pos.x).abs() <= 4.0 && (q.y - pos.y).abs() <= 4.0;
        let n = match self.last_click {
            Some((t, q, b, n)) if b == button && near(q) && now.duration_since(t) < Duration::from_millis(500) => {
                if down {
                    (n % 3) + 1
                } else {
                    n
                }
            }
            _ => 1,
        };
        if down {
            self.last_click = Some((now, pos, button, n));
        }
        n
    }

    /// 단축키. 한글 자판에서도 동작하도록 글자가 아니라 키 위치로 판별한다.
    fn shortcut(&mut self, event: &winit::event::KeyEvent) -> Option<Flow> {
        let PhysicalKey::Code(code) = event.physical_key else { return None };
        let m = self.modifiers;
        let cmd = if cfg!(target_os = "macos") { m.super_key() } else { m.control_key() };
        let back_fwd_mod = if cfg!(target_os = "macos") { m.super_key() } else { m.alt_key() };
        let page = self.active_page();
        // 메뉴가 떠 있는 동안 단축키는 쉰다 (Esc·Enter는 메뉴가 받는다)
        if self.page_menu.is_some() || self.chrome.more_open {
            return None;
        }
        // 끄는 중의 Esc는 끌기 취소가 먼저 (Peek·전체 화면이 가져가지 않게)
        if code == KeyCode::Escape && event.state.is_pressed() && self.drag_now.is_some() {
            self.drag_released_on(None);
            return Some(Flow::Continue);
        }
        if code == KeyCode::Escape
            && let Some(p) = self.fullscreen
        {
            self.pages.engine.exit_fullscreen(p);
            return Some(Flow::Continue);
        }
        if let Some(cmd) = input::media_key(code, cmd, m.alt_key(), m.shift_key()) {
            self.run_media(cmd);
            return Some(Flow::Continue);
        }
        if cmd
            && m.shift_key()
            && !m.alt_key()
            && let Some(c) = exts::key_char(code)
            && self.ext_key(c)
        {
            return Some(Flow::Continue);
        }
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
                self.focus_page(page, false);
            }
            KeyCode::KeyF if cmd && m.shift_key() => self.chrome.focus = !self.chrome.focus,
            KeyCode::KeyL if cmd && m.shift_key() => {
                let _ = self.command(Command::FillLogin(0));
            }
            KeyCode::KeyD if cmd && m.shift_key() => {
                let _ = self.command(Command::ToggleWebDark);
            }
            KeyCode::Comma if input::settings_key(code, cmd, m.shift_key()) => {
                let _ = self.command(Command::OpenSettings(None));
            }
            KeyCode::KeyJ if input::downloads_key(code, cmd, m.shift_key()) => {
                let _ = self.command(Command::ToggleDownloads);
            }
            KeyCode::KeyM if input::notes_key(code, cmd, m.shift_key()) => {
                let _ = self.command(Command::ShowSide(eve_ui::side::SidePane::Notes));
            }
            KeyCode::KeyJ if cmd => {
                let _ = self.command(Command::ToggleAiPanel);
            }
            KeyCode::KeyR if cmd => self.reload_active(),
            KeyCode::F5 => self.reload_active(),
            KeyCode::F9 => {
                let _ = self.command(Command::ToggleReader);
            }
            KeyCode::Tab if m.control_key() => {
                let n = self.tabs.len();
                let next = if m.shift_key() { (self.active + n - 1) % n } else { (self.active + 1) % n };
                self.activate(next);
            }
            KeyCode::Backslash if cmd => self.chrome.sidebar_expanded = !self.chrome.sidebar_expanded,
            KeyCode::ArrowLeft if back_fwd_mod && self.page_has_keyboard() => self.pages.engine.back(page?),
            KeyCode::ArrowRight if back_fwd_mod && self.page_has_keyboard() => self.pages.engine.forward(page?),
            KeyCode::BracketLeft if cfg!(target_os = "macos") && m.super_key() => self.pages.engine.back(page?),
            KeyCode::BracketRight if cfg!(target_os = "macos") && m.super_key() => self.pages.engine.forward(page?),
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
        self.focus_page(self.active_page(), false);
        self.window.request_redraw();
    }

    /// 테두리 없는 창: 가장자리 6px에서 크기 조절
    fn update_resize_edge(&mut self) {
        let size = self.window.inner_size();
        let (x, y, w, h) = (self.cursor_pos.x, self.cursor_pos.y, size.width as f64, size.height as f64);
        let e = 6.0 * self.window.scale_factor();
        let dir = if self.maximized {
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

    /// 엔진을 돌리고 알린 일에 반응한다. 보이는 페이지의 새 화면을 받고, 때가 되면 다음 화면을 부른다
    fn engine_tick(&mut self) -> Flow {
        while self.clock.take_due(Instant::now()) {}
        // 최소화·가려짐·크기 0이면 화면을 부르지 않는다 (CPU 0). 이벤트 순서는 OS마다 달라 매번 창 상태에서 정한다
        let size = self.window.inner_size();
        // 화면 속 화면이 열려 있으면 메인 창을 내려도 그 영상은 계속 화면을 받는다
        let hidden = self.pip.is_none()
            && (self.force_paused
                || self.occluded
                || size.width == 0
                || size.height == 0
                || self.window.is_minimized() == Some(true));
        if self.frames.set_paused(hidden) {
            // 다시 보이면 보이는 페이지를 한 번 다시 그리게 한다: 움직임 없는 페이지는 새 화면을 보내지 않는다
            for p in self.shown.clone() {
                self.pages.engine.invalidate(p);
            }
            self.frames.activity(Instant::now());
        }
        let events = self.pages.update();
        self.ext_pump();
        let mut redraw = false;
        let mut logins = Vec::new();
        for (tab, ev) in events {
            if !matches!(ev, PageEvent::FrameReady) {
                redraw = true;
            }
            if self.on_page_event(tab, ev, &mut logins) == Flow::Exit {
                return Flow::Exit;
            }
        }
        // 크롬 엔진 페이지를 닫는 일은 페이지 소식을 다 본 뒤에
        self.os_pump();
        for (page, ev) in self.pages.take_downloads() {
            self.on_download(page, ev);
            redraw = true;
        }
        for (reply, value) in self.pages.take_replies() {
            match reply {
                Reply::Probe(id) => {
                    if let Ok(serde_json::Value::String(text)) = value
                        && let Some(p) = tabs::parse_probe(&text)
                    {
                        self.probes.insert(id, p);
                    }
                }
                Reply::Slot(slot) => {
                    agent::fill_slot(&slot, value);
                    redraw = true;
                }
                Reply::Media => {
                    if let Ok(serde_json::Value::String(text)) = value
                        && !text.is_empty()
                    {
                        self.note = Some((text, Instant::now()));
                        redraw = true;
                    }
                }
                Reply::PipRect { tab, open } => {
                    let text = match value {
                        Ok(serde_json::Value::String(t)) => t,
                        _ => String::new(),
                    };
                    self.on_pip_rect(tab, open, &text);
                    redraw = true;
                }
            }
        }
        self.pip_tick();
        if !logins.is_empty() {
            self.absorb_logins(logins);
            redraw = true;
        }
        let now = Instant::now();
        let shown: Vec<PageId> = self.shown.iter().copied().collect();
        // 페이지가 전체 화면을 원하면 창도 전체 화면으로. 그 페이지가 안 보이게 되면(탭 바꾸기·닫기) 끝낸다
        let fs = self.pages.fullscreen_page(&shown);
        if fs != self.fullscreen {
            if let Some(old) = self.fullscreen.filter(|old| Some(*old) != fs) {
                self.pages.engine.exit_fullscreen(old);
            }
            self.window.set_fullscreen(fs.map(|_| winit::window::Fullscreen::Borderless(None)));
            self.fullscreen = fs;
            redraw = true;
        }
        if let Some(rs) = self.painter.render_state() {
            for &p in &shown {
                if let Some(f) = self.pages.engine.take_frame(p) {
                    let mut r = rs.renderer.write();
                    self.compose.accept(p, f, &mut r, &rs.device, &rs.queue);
                    self.frames_seen += 1;
                    self.frames.activity(now);
                    let in_pip = self.pip.as_ref().filter(|x| x.page == p);
                    if let Some(x) = in_pip {
                        x.request_redraw();
                    }
                    // PiP에만 보이는 페이지(다른 탭)는 메인 창을 다시 그리지 않는다
                    if in_pip.is_none() || self.hits.iter().any(|(_, w)| *w == p) {
                        redraw = true;
                    }
                }
            }
        }
        // GPU 화면을 계속 가져오지 못한 페이지는 CPU 화면으로 다시 연다 (한 번만: 다시 연 페이지는 CPU로 만들어진다)
        let stats: Vec<(PageId, eve_engine::cef_backend::FrameStats)> =
            shown.iter().map(|p| (*p, self.pages.engine.frame_stats(*p))).collect();
        for p in compose::pages_to_reopen(&stats) {
            if let Some(tab) = self.pages.tab_of(p) {
                let url = self.page_url(p).unwrap_or_else(|| "about:blank".into());
                eprintln!("GPU 화면을 받지 못해 CPU 화면으로 다시 엽니다: {url}");
                let page = self.open_page(tab, &url);
                if tab == PEEK_TAB {
                    self.peek = Some(page);
                } else if tab == PANEL_TAB {
                    if let Some((k, _)) = self.side_page {
                        self.side_page = Some((k, page));
                    }
                } else if let Some(t) = self.tab_mut(tab) {
                    t.page = Some(page);
                }
                redraw = true;
            }
        }
        // 불러오는 중이거나 소리가 나는 페이지는 계속 주사율대로 (스스로 움직이는 화면을 놓치지 않게)
        if shown
            .iter()
            .filter_map(|p| self.pages.tab_of(*p))
            .filter_map(|t| self.pages.state(t))
            .any(|s| s.loading || s.audio)
        {
            self.frames.activity(now);
        }
        if self.frames.due(now) {
            self.loop_stats.begin_frames += 1;
            for &p in &shown {
                self.pages.engine.begin_frame(p);
            }
        }
        if redraw {
            self.window.request_redraw();
        }
        if let Some(until) = self.video_until {
            let done = self.tabs.iter().any(|t| self.pages.state(t.id).is_some_and(|s| s.title == VIDEO_DONE_TITLE));
            if done || Instant::now() > until {
                if !done {
                    eprintln!("영상 측정: {}초 안에 페이지가 끝나지 않음", VIDEO_TIMEOUT.as_secs());
                }
                self.video_code = Some(if done { 0 } else { 1 });
                let fs: Vec<_> = self.shown.iter().map(|p| self.pages.engine.frame_stats(*p)).collect();
                eprintln!(
                    "영상 측정 루프: {}, 받은 화면 {} (GPU {}, CPU {}, 가져오기 실패 {}, 마지막 가져오기 {}us)",
                    self.loop_stats.summary(),
                    self.frames_seen,
                    fs.iter().map(|s| s.gpu_frames).sum::<u64>(),
                    fs.iter().map(|s| s.cpu_frames).sum::<u64>(),
                    fs.iter().map(|s| s.import_failures).sum::<u64>(),
                    fs.iter().map(|s| s.last_import_us).max().unwrap_or(0)
                );
                return Flow::Exit;
            }
        }
        // 연기 시험은 그리기와 따로 돈다 (최소화한 창은 다시 그려지지 않을 수 있다)
        self.smoke_step()
    }

    /// 페이지가 알린 일 하나에 반응한다
    fn on_page_event(&mut self, tab: TabId, ev: PageEvent, logins: &mut Vec<(PageId, String, LoginSignal)>) -> Flow {
        let Some(page) = self.pages.page(tab) else { return Flow::Continue };
        let url = self.pages.state(tab).map(|s| s.url.clone()).unwrap_or_default();
        if let Some(s) = self.pages.state(tab).cloned()
            && let Some(t) = self.tab_mut(tab)
        {
            t.refresh_from(&s);
        }
        if self.on_drag_event(page, &ev) {
            return Flow::Continue;
        }
        if let PageEvent::UrlChanged(u) = &ev {
            self.guard_url_changed(tab, u);
        }
        match ev {
            PageEvent::LoadStarted => {
                self.page_menu_gone(Some(page));
                if let Some(dark) = hooks::dark_for_url(&url, self.web_dark, &self.sites) {
                    self.pages.engine.set_dark(page, dark);
                }
                self.inject(page, &url, LoadPhase::Started);
                self.zap_navigated(tab);
                self.clean_left(Some(tab));
                self.reader_navigated(tab);
                self.os_check_url(tab, &url);
                if let Some(js) = self.os_watch_js() {
                    self.pages.engine.eval(page, js);
                }
            }
            PageEvent::LoadFinished { .. } => {
                self.inject(page, &url, LoadPhase::Finished);
                if self.pick_chip && url.starts_with("http") {
                    self.pages.engine.eval(page, crate::reader::PICK_JS);
                }
                self.ext_tab_updated(tab);
                if url.starts_with("http") {
                    let title = self.pages.state(tab).map(|s| s.title.clone()).unwrap_or_default();
                    settings::remember(&mut self.history, &url, &title);
                    self.history_dirty = true;
                }
                // 깨운 탭: 다 불러왔으면 스크롤을 되돌리고 썸네일 덮개를 걷는다
                let restore = self.tab_mut(tab).filter(|t| t.waking).map(|t| {
                    t.waking = false;
                    t.thumb_tex = None;
                    t.scroll
                });
                if let Some(scroll) = restore
                    && scroll != (0, 0)
                {
                    self.run_js(Some(page), &tabs::scroll_js(scroll));
                }
            }
            PageEvent::Console { text, .. } if ostab::is_drm_denied(&text) => self.os_denied(tab),
            PageEvent::Console { text, .. } if text.starts_with("__eve_read__:") => {
                if let Some(sig) = crate::reader::parse_read(&text) {
                    self.reader_signal(tab, sig);
                }
            }
            PageEvent::Console { text, .. } if text.starts_with("__eve_pick__:") => {
                if let Some((act, text)) = crate::reader::parse_pick(&text) {
                    self.pick_signal(tab, act, text);
                }
            }
            PageEvent::Console { text, .. } if text.starts_with("__eve_zap") => {
                if let Some(sig) = sitejs::parse_zap(&text) {
                    self.zap_signal(tab, sig);
                }
            }
            PageEvent::Console { text, .. } => match hooks::console_action(&text, self.debug) {
                ConsoleAction::Debug(m) => eprintln!("{m}"),
                ConsoleAction::Collected { classes, ids } => {
                    let css = self.shield.read().ok().and_then(|sh| sh.generic_css(&url, &classes, &ids));
                    if let Some(css) = css {
                        let js = format!(
                            "(function(){{var s=document.getElementById('eve-generic');if(!s){{s=document.createElement('style');\
s.id='eve-generic';(document.head||document.documentElement).appendChild(s);}}s.textContent={};}})()",
                            sitejs::js_string(&css)
                        );
                        self.run_js(Some(page), &js);
                    }
                }
                ConsoleAction::Login(sig) => logins.push((page, url, sig)),
                ConsoleAction::Ignore => {}
            },
            // 웹 패널이 연 새 페이지는 패널 안이 아니라 새 탭으로
            PageEvent::NewPage { page: child, url: child_url, kind } if tab == PANEL_TAB => {
                let kind = if kind == OpenKind::BackgroundTab { kind } else { OpenKind::ForegroundTab };
                self.adopt_new_page(child, child_url, kind)
            }
            PageEvent::NewPage { page: child, url: child_url, kind } => self.adopt_new_page(child, child_url, kind),
            PageEvent::ContextMenu(info) => self.open_page_menu(tab, page, info),
            // 입력기 후보 창을 조합 중인 글자 아래로 (키보드를 받는 페이지일 때만)
            PageEvent::ImeArea(x, y, w, h) if self.key_target() == Some(page) => {
                if let Some((r, _)) = self.hits.iter().find(|(_, p)| *p == page) {
                    let s = self.scale() as f64;
                    let pos = winit::dpi::PhysicalPosition::new((r.min.x + x) as f64 * s, (r.min.y + y) as f64 * s);
                    let size = winit::dpi::PhysicalSize::new(w as f64 * s, h as f64 * s);
                    self.window.set_ime_cursor_area(pos, size);
                }
            }
            PageEvent::PopupBlocked { url } => {
                if self.debug {
                    eprintln!("팝업을 막았습니다: {url}");
                }
            }
            // 다운로드 소식은 탭과 따로 온다 (`Pages::take_downloads`)
            PageEvent::Download { .. } => {}
            // 페이지가 스스로 닫혔다 (window.close)
            PageEvent::Closed => {
                self.page_menu_gone(Some(page));
                if tab == PANEL_TAB {
                    self.chrome.ai.open = false;
                    self.sync_side_page();
                } else if tab == PEEK_TAB {
                    self.close_peek();
                } else if let Some(i) = self.index_of(tab) {
                    return self.close_tab(i);
                }
            }
            _ => {}
        }
        Flow::Continue
    }

    /// 불러오는 단계에 맞춰 페이지에 스크립트를 넣는다 (요소 숨기기·사이트 꾸미기·다크·로그인 감시·확장)
    fn inject(&mut self, page: PageId, url: &str, phase: LoadPhase) {
        let scripts = {
            let Ok(shield) = self.shield.read() else { return };
            let ctx =
                HookCtx { shield: &shield, sites: &self.sites, watch_logins: self.watch_logins, exts: &self.exts };
            hooks::scripts_for(url, phase, &ctx)
        };
        for js in scripts {
            self.pages.engine.eval(page, &js);
        }
    }

    /// 페이지가 연 새 페이지: Shift+클릭과 크기를 정한 팝업(로그인 창 등)은 미리보기 카드,
    /// Ctrl+클릭은 뒤 탭, 그 밖은 새 탭 (opener가 이어져 있다)
    fn adopt_new_page(&mut self, page: PageId, url: String, kind: OpenKind) {
        if new_page_in_peek(kind, self.peek.is_some()) {
            self.pages.adopt(PEEK_TAB, page);
            self.peek = Some(page);
            self.focus_page(self.active_page(), false);
            self.focus_page(Some(page), true);
            self.window.request_redraw();
            return;
        }
        let id = self.alloc_id();
        self.pages.adopt(id, page);
        let now = self.now();
        self.life.open(id, now);
        let mut t = Tab::awake(id, page);
        t.url = url;
        self.tabs.push(t);
        if kind != OpenKind::BackgroundTab {
            self.activate(self.tabs.len() - 1);
        }
        self.ext_tab_created(id);
        self.window.request_redraw();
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
        if self.tabs.is_empty() {
            return Flow::Exit;
        }
        // 웹 패널 페이지를 옆 패널 상태에 맞춘다 (고르면 열고, 닫으면 닫는다)
        self.sync_side_page();
        self.side_title();
        if self.tabs[self.active].is_asleep() {
            self.activate(self.active);
        }
        let page = self.active_page();
        if page.is_none() && !self.tabs[self.active].os_live {
            return Flow::Exit;
        }
        let t = Instant::now();
        self.timers();
        self.loop_stats.span("timers", t.elapsed());
        let t = Instant::now();
        self.ai_tick();
        self.clean_tick();
        self.reader_tick();
        self.loop_stats.span("ai", t.elapsed());
        let t = Instant::now();
        if self.update_tick() == Flow::Exit {
            return Flow::Exit;
        }
        self.loop_stats.span("update", t.elapsed());
        let t = Instant::now();
        self.poll_desktop();
        self.loop_stats.span("desktop", t.elapsed());
        let view_started = Instant::now();
        // 몇 초마다 점검할 수 있게 깨워 둔다
        self.egui_ctx.request_repaint_after(TICK);
        if self.note.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(6)) {
            self.note = None;
        }

        self.sync_favicons();
        self.fix_tab_stacks();
        let tabs: Vec<TabView> = (0..self.tabs.len())
            .map(|i| {
                let t = &self.tabs[i];
                TabView {
                    icon: self.favicons.get(&t.id).map(|(_, tex)| tex.id()),
                    audible: self.pages.state(t.id).is_some_and(|s| tabs::audible(s, self.probes.get(&t.id))),
                    muted: self.muted.contains(&t.id),
                    stack: t.stack,
                    title: t.title.clone(),
                    url: t.url.clone(),
                    loading: self.pages.state(t.id).is_some_and(|s| s.loading),
                    lamp: self.lamp_of(i),
                    memory: if self.show_memory && !t.is_asleep() {
                        self.probes.get(&t.id).map(|p| p.heap).filter(|b| *b > 0)
                    } else {
                        None
                    },
                }
            })
            .collect();
        let url = tabs[self.active].url.clone();
        let title = format!("{} — Eve", tabs[self.active].label());
        if title != self.title {
            self.window.set_title(&title);
            self.title = title;
        }
        self.chrome.maximized = self.maximized;

        let space_names: Vec<String> = self.spaces.iter().map(|s| s.name.clone()).collect();
        let active_id = self.tabs[self.active].id;
        let state = self.pages.state(active_id).cloned().unwrap_or_default();
        // 상태 줄: 링크에 올린 마우스 > 잠깐 알림 (받는 중인 다운로드는 다운로드 버튼의 고리가 보인다)
        let status = state.status.clone().or_else(|| self.note.as_ref().map(|(n, _)| n.clone()));
        let dl_view = self.downloads_view();
        let danger_v = self.danger_view().cloned();
        let tile_pages: Vec<PageId> =
            self.tiles.iter().filter_map(|id| self.index_of(*id)).filter_map(|i| self.tabs[i].page).collect();
        let view = if self.tiles.len() >= 2 && self.tiles.contains(&active_id) && tile_pages.len() == self.tiles.len() {
            let k = tile_pages.iter().position(|p| Some(*p) == page).unwrap_or(0);
            View::Tiles(tile_pages, k)
        } else if self.tabs[self.active].os_live {
            View::Os(eve_osweb::engine_name())
        } else if self.tabs[self.active].is_blank() {
            View::Dashboard
        } else {
            // 깨우는 중이면 썸네일을 덮는다 (텍스처는 처음 한 번만 만든다)
            let t = &mut self.tabs[self.active];
            if t.waking
                && t.thumb_tex.is_none()
                && let Some(img) = t.thumb.as_deref().and_then(tabs::decode_thumb)
            {
                t.thumb_tex = Some(self.egui_ctx.load_texture("eve-thumb", img, egui::TextureOptions::LINEAR));
            }
            match page {
                Some(p) => View::Single(p, if t.waking { t.thumb_tex.clone() } else { None }),
                None => View::Dashboard,
            }
        };
        let peek = self.peek.map(|p| {
            let s = self.pages.state(PEEK_TAB).cloned().unwrap_or_default();
            (p, s.title, s.url)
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
        let (site, fill_users, passwords) = self.site_info(page, &url);
        let login_menu = self.login_menu(page, &url);
        let save_login = self.pending_login.as_ref().map(|(origin, user, _)| SaveLogin {
            origin: origin.clone(),
            username: user.clone(),
            update: self.vault.as_ref().is_some_and(|v| v.find(origin).iter().any(|e| &e.username == user)),
        });
        let ext_views = self.ext_views();
        let settings_view = self.settings_view();
        let ext_bar = self.ext_bar();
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
        // 창 유리: 페이지 모서리를 둥글게 깎는다 (그 밖으로 바탕화면이 비친다)
        let corner = if see_through { eve_ui::tokens::radius::page() } else { 0.0 };
        let stacks = self.spaces[self.cur_space].stacks.clone();
        let notes_view =
            (self.chrome.ai.open && self.chrome.ai.pane == eve_ui::side::SidePane::Notes).then(|| self.notes_view());
        let layout_names: Vec<String> = self.spaces[self.cur_space].layouts.iter().map(|l| l.name.clone()).collect();
        let frame = Frame {
            stacks: &stacks,
            layouts: &layout_names,
            web_panels: &self.web_panels,
            notes: notes_view.as_ref(),
            page_menu: self.page_menu.as_ref().map(|m| &m.view),
            see_through,
            desk: if see_through { self.desk.as_ref() } else { None },
            info: self.upd.card.clone(),
            window_wallpaper,
            ai: ai_view,
            tabs: &tabs,
            active: self.active,
            can_go_back: state.can_back,
            can_go_forward: state.can_forward,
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
            downloads: Some(&dl_view),
            settings: settings_view.as_ref(),
            ext: ext_bar.as_ref(),
            os_engine: self.tabs[self.active].os_live.then(eve_osweb::engine_name),
            os_capable: eve_osweb::supported(),
            zapping: self.zapping.is_some_and(|z| self.tabs.get(self.active).is_some_and(|t| t.id == z)),
            clean: self.clean.view(self.tabs.get(self.active).map(|t| t.id)),
            reading: self.active_reading(),
            drag_search: self.drag_search,
            danger: danger_v.as_ref(),
            crashed: state.crashed && matches!(view, View::Single(..) | View::Tiles(..)),
            safe_browsing: self.safe_browsing(),
            drag_hint: self.drag_hint.as_ref().map(|(t, p)| (t.as_str(), *p)),
            speaking: self.active_speaking(),
            translate: self.tr_view(),
            translated: self.tabs.get(self.active).is_some_and(|t| self.translated.contains(&t.id)),
        };
        let side_p = self.side_page_id();
        let (palette, chrome, compose) = (&self.palette, &mut self.chrome, &self.compose);
        let (dash_ui, dash, ratio) = (&mut self.dash_ui, &mut self.spaces[self.cur_space].dash, &mut self.ratio);
        let mut actions = Vec::new();
        let mut content = egui::Rect::NOTHING;
        let mut covers = Vec::new();
        let mut hits: Vec<(egui::Rect, PageId)> = Vec::new();
        let mut pane_actions = Vec::new();
        let mut peek_out = None;
        let mut hidden_hits: Vec<(egui::Rect, PageId)> = Vec::new();
        let mut os_rect = None;
        self.loop_stats.span("view", view_started.elapsed());
        let ui_started = Instant::now();
        let raw = self.egui_state.take_egui_input(&self.window);
        let ctx = self.egui_ctx.clone();
        let fullscreen = self.fullscreen;
        let mut out = ctx.run_ui(raw, |ui| {
            // 전체 화면: UI를 합치지 않고 페이지만 창 가득 (검은 바탕, 둥근 모서리 없이)
            if let Some(p) = fullscreen {
                let rect = ui.max_rect();
                ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
                paint_page_tex(ui, compose.texture(p), rect, 0.0);
                hits.push((rect, p));
                content = rect;
                return;
            }
            let mut paint_page = |ui: &mut egui::Ui, lk: &Look, rect: egui::Rect| -> Painted {
                let mut painted = Painted::default();
                match &view {
                    View::Dashboard => {
                        // 창이 단색이면 배경 그림은 새 탭 카드 안에만 깐다
                        if !window_wallpaper && let Some(bd) = lk.backdrop {
                            bd.paint_in(ui.painter(), lk.screen, rect, eve_ui::tokens::radius::page());
                        }
                        let o = dashboard::draw(ui, lk, dash_ui, dash, rect, now, &recent);
                        painted.dock = o.search;
                        painted.open_palette = o.open_palette;
                        if let Some(u) = o.navigate {
                            painted.actions.push(Action::Navigate(u));
                        }
                    }
                    View::Single(p, thumb) => {
                        paint_page_tex(ui, compose.texture(*p), rect, corner);
                        if let Some(tex) = thumb {
                            paint_thumb(ui, tex, rect);
                        }
                        painted.pages.push(rect);
                        hits.push((rect, *p));
                    }
                    View::Os(engine) => {
                        // 웹뷰가 이 자리를 덮는다. 떠 있는 UI 때문에 웹뷰가 비키면 이 안내가 보인다
                        let p = ui.painter();
                        p.rect_filled(rect, corner, lk.surface);
                        p.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            format!("{engine} 엔진으로 보는 중"),
                            egui::FontId::proportional(14.0),
                            lk.text_faint,
                        );
                        os_rect = Some(rect);
                        painted.pages.push(rect);
                    }
                    View::Tiles(ps, k) => {
                        let panes = panes::layout(rect, ps.len(), *ratio);
                        for (p, r) in ps.iter().zip(&panes) {
                            paint_page_tex(ui, compose.texture(*p), *r, corner);
                            hits.push((*r, *p));
                        }
                        painted.active = panes.get(*k).copied();
                        pane_actions = panes::chrome(ui, lk, rect, &panes, *k, ratio);
                        painted.covers = panes::covers(&panes, ui.input(|i| i.pointer.hover_pos()));
                        painted.pages = panes;
                    }
                }
                if let Some((p, title, url)) = &peek {
                    let o = panes::peek(ui, lk, ui.max_rect(), title, url);
                    paint_page_tex(ui, compose.texture(*p), o.page, corner);
                    // Peek가 열려 있으면 마우스는 Peek로만. 아래 페이지도 계속 보인다
                    let below: Vec<(egui::Rect, PageId)> = std::mem::take(&mut hits);
                    hits.push((o.page, *p));
                    painted.pages.push(o.page);
                    hidden_hits = below;
                    peek_out = Some(o);
                }
                painted
            };
            let drawn = eve_ui::chrome::draw(ui, palette, chrome, &frame, &mut paint_page);
            // 웹 패널: 옆 패널이 잡아 둔 그림 자리에 페이지를 넣는다 (팔레트·설정 창보다 아래)
            if let (Some((r, idx)), Some(p)) = (drawn.side_page, side_p) {
                let shape = match compose.texture(p) {
                    Some((id, _)) => egui::epaint::RectShape::filled(
                        r,
                        egui::CornerRadius::same(eve_ui::tokens::radius::control()),
                        egui::Color32::WHITE,
                    )
                    .with_texture(id, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0))),
                    None => egui::epaint::RectShape::filled(
                        r,
                        egui::CornerRadius::same(eve_ui::tokens::radius::control()),
                        egui::Color32::WHITE,
                    ),
                };
                ui.painter().set(idx, shape);
                if peek_out.is_some() {
                    hidden_hits.push((r, p));
                } else {
                    hits.push((r, p));
                }
            }
            actions = drawn.actions;
            content = drawn.content;
            covers = drawn.covers;
        });
        self.content = content;
        self.covers = covers;
        let os_covers = self.covers.clone();
        self.os_sync(os_rect, &os_covers);
        // 보이는 페이지: 그린 자리에 크기를 맞추고 보이게 한다 (Peek 아래 페이지도 보인다)
        let mut visible: Vec<(PageId, egui::Rect)> = hits.iter().map(|(r, p)| (*p, *r)).collect();
        visible.extend(hidden_hits.iter().map(|(r, p)| (*p, *r)));
        self.sync_visibility(&visible);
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
        if self.resize_dir.is_none()
            && let Some((p, _)) = self.page_at(self.cursor_pos)
        {
            let c = self.pages.tab_of(p).and_then(|t| self.pages.state(t)).map_or(CursorKind::Default, |s| s.cursor);
            self.page_cursor = c;
            self.window.set_cursor(map_cursor(c));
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

        self.egui_state.handle_platform_output(&self.window, std::mem::take(&mut out.platform_output));
        self.loop_stats.ui_total += ui_started.elapsed();
        let tess_started = Instant::now();
        let prims = self.egui_ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
        self.loop_stats.tess_total += tess_started.elapsed();
        // 창 유리: 투명하게 지우고 그린다 (칠하지 않은 곳·반투명한 곳으로 바탕화면이 비친다)
        let clear = if see_through { [0.0, 0.0, 0.0, 0.0] } else { [0.0, 0.0, 0.0, 1.0] };
        let paint_started = Instant::now();
        self.loop_stats.upload_bytes += out
            .textures_delta
            .set
            .values()
            .flat_map(|ds| ds.iter())
            .map(|d| d.image.width() as u64 * d.image.height() as u64 * 4)
            .sum::<u64>();
        self.painter.paint_and_update_textures(
            egui::ViewportId::ROOT,
            out.pixels_per_point,
            clear,
            &prims,
            &mut out.textures_delta,
            Vec::new(),
            &self.window,
        );
        self.loop_stats.paint_total += paint_started.elapsed();
        Flow::Continue
    }

    fn apply(&mut self, action: Action) -> Flow {
        let page = self.active_page();
        match action {
            Action::Activate(i) => self.activate(i),
            Action::Close(i) => return self.close_tab(i),
            Action::MoveTab { from, to } => {
                // 타일은 TabId로 기억하므로 그대로 둔다
                self.active = tabs::move_item(&mut self.tabs, from, to, self.active);
                let mut ids: Vec<Option<u32>> = self.tabs.iter().map(|t| t.stack).collect();
                let at = to.min(ids.len().saturating_sub(1));
                tabs::after_move(&mut ids, at);
                self.set_stack_ids(&ids);
            }
            Action::ToggleMute(i) => {
                if let Some(t) = self.tabs.get(i).map(|t| t.id) {
                    let on = !self.muted.remove(&t);
                    if on {
                        self.muted.insert(t);
                    }
                    if let Some(p) = self.pages.page(t) {
                        self.pages.engine.set_muted(p, on);
                    }
                }
            }
            Action::NewTab => {
                self.new_tab(Url::parse("about:blank").expect("고정 주소"));
                self.open_address();
            }
            Action::Back => {
                if let Some(v) = self.active_os() {
                    v.back();
                } else if let Some(p) = page {
                    self.pages.engine.back(p);
                }
            }
            Action::Forward => {
                if let Some(v) = self.active_os() {
                    v.forward();
                } else if let Some(p) = page {
                    self.pages.engine.forward(p);
                }
            }
            Action::Reload => self.reload_active(),
            Action::Navigate(text) => match Url::parse(&resolve_input(&text)) {
                Ok(url) => {
                    if let Some(v) = self.active_os() {
                        v.load(url.as_str());
                        self.tabs[self.active].url = url.to_string();
                    } else if let Some(p) = page {
                        self.pages.engine.load(p, url.as_str());
                        self.focus_page(Some(p), true);
                    }
                }
                Err(e) => eprintln!("주소를 열 수 없습니다: {text} ({e})"),
            },
            Action::AddressClosed => self.focus_page(page, true),
            Action::Window(WindowAction::Close) => return Flow::Exit,
            Action::Window(WindowAction::Minimize) => self.window.set_minimized(true),
            Action::Window(WindowAction::ToggleMaximize) => self.window.set_maximized(!self.maximized),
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
        if self.ai_command(&c)
            || self.ext_command(&c)
            || self.update_command(&c)
            || self.download_command(&c)
            || self.custom_command(&c)
            || self.os_command(&c)
            || self.boost_command(&c)
            || self.reader_command(&c)
        {
            return Flow::Continue;
        }
        match c {
            // 꾸미기·AI 테마·확장 명령은 위의 `custom_command`·`ai_command`·`ext_command`가 이미 처리했다
            Command::ToggleExtPanel
            | Command::ExtButton(_)
            | Command::ExtUi { .. }
            | Command::ExtCommand { .. }
            | Command::OpenSettings(_)
            | Command::CloseSettings
            | Command::SetStyle(_)
            | Command::SetMode(_)
            | Command::SetAccent(_)
            | Command::SetHue(_)
            | Command::ThemeExport
            | Command::ThemeImport(_)
            | Command::AiTheme(_)
            | Command::AiThemeApply
            | Command::AiThemeUndo
            | Command::ResetLook => {}
            Command::Menu(op) => self.menu_op(op),
            Command::OpenPalette => {
                let page = self.active_page();
                self.chrome.open_palette();
                self.focus_page(page, false);
            }
            Command::CloseTab => return self.close_tab(self.active),
            Command::SetLayout(l) => self.chrome.layout = l,
            Command::ToggleSidebar => self.chrome.sidebar_expanded = !self.chrome.sidebar_expanded,
            Command::ToggleFocus => self.chrome.focus = !self.chrome.focus,
            Command::ToggleGlass => {
                // 유리 효과: 유리 카드 + 창 뒤로 바탕화면 비침(OS 흐림)을 함께 켜고 끈다
                self.chrome.glass = !self.chrome.glass;
                eve_ui::tokens::set_style(eve_ui::tokens::Style {
                    glass: self.chrome.glass,
                    ..eve_ui::tokens::style()
                });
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
            Command::DropOnPage { tab, side } => self.drop_on_page(tab, side == eve_ui::command::Side::Left),
            Command::StackTabs { from, onto } => self.stack_tabs(from, onto),
            Command::Unstack(i) => {
                let mut ids: Vec<Option<u32>> = self.tabs.iter().map(|t| t.stack).collect();
                let (order, active) = tabs::unstack(&mut ids, i, self.active);
                tabs::apply_order(&mut self.tabs, &order);
                self.active = active;
                self.set_stack_ids(&ids);
            }
            Command::ToggleStack(id) => {
                if let Some(s) = self.spaces[self.cur_space].stacks.iter_mut().find(|s| s.id == id) {
                    s.collapsed = !s.collapsed;
                }
            }
            Command::RenameStack(id, name) => {
                if let Some(s) = self.spaces[self.cur_space].stacks.iter_mut().find(|s| s.id == id) {
                    s.name = name.chars().take(40).collect();
                }
            }
            Command::Untile => self.tiles.clear(),
            Command::SaveLayout(name) => self.save_layout(name),
            Command::OpenLayout(i) => self.open_layout(i),
            Command::DeleteLayout(i) => {
                let list = &mut self.spaces[self.cur_space].layouts;
                if i < list.len() {
                    let gone = list.remove(i);
                    self.note = Some((format!("배치를 지웠습니다: {}", gone.name), Instant::now()));
                }
            }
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
                        // OS 엔진 탭이었으면 잠든 탭으로 넣고 깨운다 (깨울 때 OS 엔진으로 연다)
                        Ok(_) if a.os => {
                            let id = self.alloc_id();
                            let now = self.now();
                            self.life.open_asleep(id, now);
                            let mut t = Tab::asleep(id, a.url, a.title);
                            t.os_want = true;
                            self.tabs.push(t);
                            self.activate(self.tabs.len() - 1);
                        }
                        Ok(u) => self.new_tab(u),
                        Err(e) => eprintln!("보관함의 주소를 열 수 없습니다: {} ({e})", a.url),
                    }
                }
            }
            Command::ClearArchive => self.spaces[self.cur_space].archive.clear(),
            Command::ToggleShield => {
                let on = match self.shield.write() {
                    Ok(mut sh) => {
                        sh.enabled = !sh.enabled;
                        sh.enabled
                    }
                    Err(_) => true,
                };
                eprintln!("광고 차단 {}", if on { "켬" } else { "끔" });
                self.reload_active();
            }
            Command::ToggleShieldSite => {
                let host = self.active_host();
                if !host.is_empty() {
                    if let Ok(mut sh) = self.shield.write() {
                        let allowed = sh.allowed_sites().any(|h| *h == host);
                        sh.set_allowed(&host, !allowed);
                    }
                    self.reload_active();
                }
            }
            Command::ToggleSiteDark => {
                // 지금 보이는 것과 반대로. 전체 설정과 같아지면 예외를 지운다
                let global = self.web_dark;
                let now = sitejs::dark_for(global, self.sites.get(&self.active_host()));
                let want = !now;
                self.edit_site(move |c| c.dark = if want == global { None } else { Some(want) });
                self.apply_dark(self.active_page());
            }
            Command::ToggleSiteUnlock => {
                // 끌 때는 이미 붙인 처리기를 뗄 수 없어 다시 불러온다
                let was_on = self.sites.get(&self.active_host()).is_some_and(|c| c.unlock);
                self.edit_site(|c| c.unlock = !c.unlock);
                if was_on {
                    self.reload_active();
                }
            }
            Command::SetSiteCss(css) => self.edit_site(move |c| c.css = css),
            Command::ToggleSitePanel => self.chrome.site_panel = !self.chrome.site_panel,
            Command::ToggleWebDark => {
                self.web_dark = !self.web_dark;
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
                if let Some(pw) = self.generated_pw.take() {
                    self.run_js(self.active_page(), &sitejs::fill_new_password_js(&pw));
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
            Command::TogglePickChip => self.toggle_pick_chip(),
            Command::ToggleDragSearch => self.toggle_drag_search(),
            Command::ReloadCrashed => self.reload_crashed(),
            Command::DangerBack => self.danger_back(),
            Command::DangerProceed => self.danger_proceed(),
            Command::ToggleSafeBrowsing => self.toggle_safe_browsing(),
            Command::ShowSide(pane) => {
                let ai = &mut self.chrome.ai;
                if ai.open && ai.pane == pane {
                    ai.open = false;
                } else {
                    ai.open = true;
                    ai.pane = pane;
                    if pane == eve_ui::side::SidePane::Notes {
                        self.chrome.notes.focus();
                    }
                }
                self.focus_page(self.active_page(), !self.chrome.ai.open);
            }
            Command::CloseSide => {
                self.chrome.ai.open = false;
                self.focus_page(self.active_page(), true);
            }
            Command::PinWebPanel => self.pin_web_panel(),
            Command::SideBack => self.side_back(),
            Command::SideReload => self.side_reload(),
            Command::SideToTab => self.side_to_tab(),
            Command::AddNote(text) => {
                self.add_note(&text);
            }
            Command::EditNote(id, text) => {
                crate::notes::edit(&mut self.notes, id, &text);
                self.notes_dirty = Some(Instant::now());
            }
            Command::DeleteNote(id) => {
                self.notes.retain(|n| n.id != id);
                self.notes_dirty = Some(Instant::now());
            }
            Command::OpenNoteSource(id) => {
                if let Some(u) = self.notes.iter().find(|n| n.id == id).and_then(|n| Url::parse(&n.url).ok()) {
                    self.new_tab(u);
                }
            }
            Command::NotesOnlyPage(on) => self.notes_only_page = on,
            Command::UnpinWebPanel(i) => self.unpin_web_panel(i),
            // 업데이트·정보 명령은 위의 `update_command`가 이미 처리했다
            Command::UpdateCheckNow
            | Command::UpdateInstall
            | Command::UpdateNotes
            | Command::UpdateSkip
            | Command::InfoClose
            | Command::ToggleUpdateCheck
            | Command::ShowAbout
            | Command::OpenUrl(_) => {}
            // OS 엔진 명령은 위의 `os_command`가 이미 처리했다
            Command::OpenInOsEngine | Command::BackToChrome | Command::OpenInDefaultBrowser => {}
            // 사이트 부스트는 `boost_command`가 처리했다
            Command::ZapStart
            | Command::ZapEnd
            | Command::UnhideAll
            | Command::SetSiteFont(_)
            | Command::SetSiteHue(_)
            | Command::AiCleanSite
            | Command::AiCleanApply
            | Command::AiCleanUndo
            | Command::ToggleReader
            | Command::AiSummarize
            | Command::ReadAloud
            | Command::ReadAloudStop
            | Command::TranslatePage
            | Command::TranslateRestore
            | Command::TranslateSelection
            | Command::TranslateCopy
            | Command::TranslateClose => {}
            // 다운로드 명령은 위의 `download_command`가 이미 처리했다
            Command::ToggleDownloads
            | Command::Download(..)
            | Command::ClearDownloads
            | Command::OpenDownloadFolder => {}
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
                    self.egui_ctx.copy_text(e.password.clone());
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
        match self.peek {
            Some(p) => self.pages.engine.load(p, url.as_str()),
            None => self.peek = Some(self.open_page(PEEK_TAB, url.as_str())),
        }
        self.focus_page(self.active_page(), false);
        self.focus_page(self.peek, true);
        self.window.request_redraw();
    }

    fn close_peek(&mut self) {
        if self.peek.take().is_some() {
            self.close_page_of(PEEK_TAB);
            self.trim_at = Some(Instant::now() + Duration::from_secs(3));
        }
        self.focus_page(self.active_page(), true);
        self.window.request_redraw();
    }

    /// Peek를 탭으로 (다시 불러오지 않는다). `tile`이면 지금 탭 옆에 타일로
    fn peek_to_tab(&mut self, tile: bool) {
        let Some(p) = self.peek.take() else { return };
        let id = self.alloc_id();
        self.pages.rename(PEEK_TAB, id);
        let now = self.now();
        self.life.open(id, now);
        let at = (self.active + 1).min(self.tabs.len());
        let mut t = Tab::awake(id, p);
        if let Some(s) = self.pages.state(id) {
            t.refresh_from(s);
        }
        self.tabs.insert(at, t);
        if tile {
            self.tile_with(at);
        } else {
            self.activate(at);
        }
    }

    /// 지금 탭 옆에 `i`번째 탭을 타일로 놓는다 (최대 4개). 페이지마다 텍스처가 따로라 다시 열 필요가 없다
    /// `from` 탭을 `onto` 탭과 쌓는다 (새 쌓기 이름은 `onto`의 사이트 이름)
    fn stack_tabs(&mut self, from: usize, onto: usize) {
        if from >= self.tabs.len() || onto >= self.tabs.len() || from == onto {
            return;
        }
        let stacks = &self.spaces[self.cur_space].stacks;
        let new_id = stacks.iter().map(|s| s.id).max().map_or(1, |m| m + 1);
        let fresh = self.tabs[onto].stack.is_none();
        let name = Url::parse(&self.tabs[onto].url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
            .unwrap_or_else(|| "쌓기".into());
        let mut ids: Vec<Option<u32>> = self.tabs.iter().map(|t| t.stack).collect();
        let (order, active) = tabs::stack_onto(&mut ids, from, onto, new_id, self.active);
        tabs::apply_order(&mut self.tabs, &order);
        self.active = active;
        if fresh {
            self.spaces[self.cur_space].stacks.push(eve_ui::chrome::StackView { id: new_id, name, collapsed: false });
        }
        self.set_stack_ids(&ids);
    }

    /// 탭마다 쌓기 번호를 넣고 바로잡는다
    fn set_stack_ids(&mut self, ids: &[Option<u32>]) {
        for (t, id) in self.tabs.iter_mut().zip(ids) {
            t.stack = *id;
        }
        self.fix_tab_stacks();
        self.window.request_redraw();
    }

    /// 쌓기를 바로잡고(떨어진 구성·혼자 남은 쌓기 풀기) 쓰지 않는 쌓기 정보를 지운다
    fn fix_tab_stacks(&mut self) {
        let mut ids: Vec<Option<u32>> = self.tabs.iter().map(|t| t.stack).collect();
        tabs::fix_stacks(&mut ids);
        for (t, id) in self.tabs.iter_mut().zip(&ids) {
            t.stack = *id;
        }
        self.spaces[self.cur_space].stacks.retain(|s| ids.contains(&Some(s.id)));
    }

    /// 지금 페이지를 옆 패널에 고정하고 그 패널을 연다
    fn pin_web_panel(&mut self) {
        let Some(t) = self.tabs.get(self.active) else { return };
        let (url, title) = (t.url.clone(), t.title.clone());
        match settings::pin_web_panel(&mut self.web_panels, &url, &title) {
            Ok(()) => {
                self.chrome.ai.open = true;
                self.chrome.ai.pane = eve_ui::side::SidePane::Web(self.web_panels.len() - 1);
                self.note = Some(("옆 패널에 고정했습니다".into(), Instant::now()));
            }
            Err(e) => self.note = Some((e.into(), Instant::now())),
        }
    }

    /// 웹 패널 i번을 뺀다. 보고 있던 패널이면 옆 패널을 닫는다
    fn unpin_web_panel(&mut self, i: usize) {
        use eve_ui::side::SidePane;
        if i >= self.web_panels.len() {
            return;
        }
        self.web_panels.remove(i);
        if let SidePane::Web(k) = self.chrome.ai.pane {
            match side::after_unpin(k, i) {
                Some(k) => self.chrome.ai.pane = SidePane::Web(k),
                None => {
                    self.chrome.ai.open = false;
                    self.chrome.ai.pane = SidePane::Ai;
                }
            }
        }
        // 열린 패널 페이지의 번호도 같이 옮긴다 (번호만 바뀐 패널을 다시 불러오지 않게)
        if let Some((k, p)) = self.side_page
            && let Some(k) = side::after_unpin(k, i)
        {
            self.side_page = Some((k, p));
        }
    }

    /// 탭을 페이지 위 왼쪽·오른쪽에 끌어 놓았다: 지금 탭(칸) 옆에 타일로
    fn drop_on_page(&mut self, i: usize, left: bool) {
        let (Some(a), Some(b)) = (self.tabs.get(self.active).map(|t| t.id), self.tabs.get(i).map(|t| t.id)) else {
            return;
        };
        if a == b {
            return;
        }
        let now: &[TabId] = if self.tiles.contains(&a) { &self.tiles } else { &[] };
        let next = panes::insert_tile(now, a, b, left);
        if next.len() <= now.len().max(1) {
            if now.len() >= panes::MAX_TILES {
                self.note = Some((format!("타일은 {}개까지입니다", panes::MAX_TILES), Instant::now()));
            }
            return;
        }
        self.tiles = next;
        self.wake_tiles();
        self.focus_life();
        self.window.request_redraw();
    }

    /// 지금 타일 배치(칸마다 주소, 비율)를 이 이름으로 저장
    fn save_layout(&mut self, name: String) {
        let urls: Vec<String> =
            self.tiles.iter().filter_map(|id| self.index_of(*id)).map(|i| self.tabs[i].url.clone()).collect();
        let l = crate::settings::SplitLayout { name: name.clone(), ratio: self.ratio, urls };
        let list = &mut self.spaces[self.cur_space].layouts;
        let text = if self.tiles.len() < 2 {
            "타일로 나란히 본 뒤에 저장할 수 있습니다".to_string()
        } else {
            match crate::settings::save_layout(list, l) {
                Ok(()) => format!("배치를 저장했습니다: {name}"),
                Err(crate::settings::LayoutRefused::Full) => {
                    format!("배치는 공간마다 {}개까지입니다", crate::settings::LAYOUTS_MAX)
                }
                Err(crate::settings::LayoutRefused::TooFewWeb) => {
                    "웹 주소가 둘 이상 있어야 저장할 수 있습니다".to_string()
                }
            }
        };
        self.note = Some((text, Instant::now()));
    }

    /// 저장한 배치 열기: 같은 주소의 탭이 있으면 그 탭을, 없으면 새 탭을 열어 타일로
    fn open_layout(&mut self, i: usize) {
        let Some(l) = self.spaces[self.cur_space].layouts.get(i).cloned() else { return };
        let open: Vec<&str> = self.tabs.iter().map(|t| t.url.as_str()).collect();
        let slots = tabs::layout_slots(&open, &l.urls);
        let mut ids = Vec::new();
        for (slot, u) in slots.into_iter().zip(&l.urls) {
            match slot {
                Some(k) => ids.push(self.tabs[k].id),
                None => {
                    let Ok(url) = Url::parse(u) else { continue };
                    let tab = self.make_tab(url);
                    ids.push(tab.id);
                    let id = tab.id;
                    self.tabs.push(tab);
                    self.ext_tab_created(id);
                }
            }
        }
        if ids.len() < 2 {
            return;
        }
        self.tiles = ids;
        self.ratio = l.ratio;
        if let Some(k) = self.index_of(self.tiles[0]) {
            self.activate(k);
        }
        self.wake_tiles();
        self.focus_life();
        self.window.request_redraw();
    }

    /// 타일 안의 잠든 탭을 깨운다
    fn wake_tiles(&mut self) {
        for k in 0..self.tiles.len() {
            if let Some(i) = self.index_of(self.tiles[k])
                && self.tabs[i].is_asleep()
            {
                self.wake(i);
            }
        }
    }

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
        self.wake_tiles();
        self.focus_life();
        self.window.request_redraw();
    }
}

impl Browser {
    /// 열린 모든 페이지에 다크 모드 설정을 바로 반영
    fn apply_dark_all(&mut self) {
        let all: Vec<PageId> = self
            .tabs
            .iter()
            .chain(self.spaces.iter().flat_map(|s| s.tabs.iter()))
            .filter_map(|t| t.page)
            .chain(self.peek)
            .collect();
        for p in all {
            self.apply_dark(Some(p));
        }
    }

    /// 페이지의 다크 모드를 지금 바로 켜거나 끈다: 사이트에 밝기를 알리고, 다크 테마가 없는 페이지는 엔진이
    /// 크롬처럼 어둡게 그린다 (자동 다크 모드, 사진·그림은 뒤집지 않는다)
    fn apply_dark(&mut self, page: Option<PageId>) {
        let Some(p) = page else { return };
        let Some(url) = self.page_url(p) else { return };
        let Some(dark) = hooks::dark_for_url(&url, self.web_dark, &self.sites) else { return };
        self.pages.engine.set_dark(p, dark);
    }

    /// 사이트 아이콘을 탭 텍스처로 맞춘다: 새 아이콘은 올리고, 다른 사이트로 간 탭·닫힌 탭의 것은 지운다
    fn sync_favicons(&mut self) {
        let ids: Vec<TabId> =
            self.tabs.iter().chain(self.spaces.iter().flat_map(|s| s.tabs.iter())).map(|t| t.id).collect();
        self.favicons.retain(|id, _| ids.contains(id));
        for id in ids {
            let Some(state) = self.pages.state(id) else { continue };
            match state.favicon.clone() {
                Some(f) if !self.favicons.get(&id).is_some_and(|(old, _)| Arc::ptr_eq(old, &f)) => {
                    let img = egui::ColorImage::from_rgba_unmultiplied(f.size, &f.rgba);
                    let tex =
                        self.egui_ctx.load_texture(format!("eve-favicon-{id}"), img, egui::TextureOptions::LINEAR);
                    self.favicons.insert(id, (f, tex));
                }
                Some(_) => {}
                None => {
                    self.favicons.remove(&id);
                }
            }
        }
    }

    fn active_host(&self) -> String {
        self.tabs.get(self.active).map(|t| eve_shield::host_of(&t.url)).unwrap_or_default()
    }

    /// 지금 사이트의 꾸미기를 바꾸고 페이지에 바로 다시 넣는다
    fn edit_site(&mut self, f: impl FnOnce(&mut sitejs::SiteCfg)) {
        let host = self.active_host();
        if host.is_empty() {
            return;
        }
        let c = self.sites.entry(host.clone()).or_default();
        f(c);
        if c.is_empty() {
            self.sites.remove(&host);
        }
        let Some(p) = self.active_page() else { return };
        let url = self.page_url(p).unwrap_or_default();
        if !self.sites.contains_key(&host) {
            // 다 지웠으면 빈 스타일로 덮어쓴다
            let empty = sitejs::SiteCfg { css: " ".into(), ..Default::default() };
            let hide = self.shield.read().ok().and_then(|s| s.hide_css(&url));
            if let Some(js) = sitejs::page_script(hide.as_deref(), Some(&empty)) {
                self.pages.engine.eval(p, &js);
            }
        } else {
            self.inject(p, &url, LoadPhase::Started);
        }
    }

    /// 사이트 패널 정보, 채울 수 있는 아이디, 팔레트용 비밀번호 목록
    fn site_info(&self, page: Option<PageId>, url: &str) -> (Option<SiteView>, Vec<String>, Vec<(String, String)>) {
        let host = if url.starts_with("http") { eve_shield::host_of(url) } else { String::new() };
        let Ok(sh) = self.shield.read() else { return (None, Vec::new(), Vec::new()) };
        let origin = eve_vault::origin_of(url);
        let saved: Vec<String> = match (&self.vault, &origin) {
            (Some(v), Some(o)) => v.find(o).iter().map(|e| e.username.clone()).collect(),
            _ => Vec::new(),
        };
        let cfg = self.sites.get(&host).cloned().unwrap_or_default();
        let site = SiteView {
            blocked: page.and_then(|p| self.blocked.lock().ok().and_then(|b| b.get(&p).copied())).unwrap_or(0),
            shield_enabled: sh.enabled,
            shield_on_site: !sh.allowed_sites().any(|h| *h == host),
            dark: sitejs::dark_for(self.web_dark, Some(&cfg)),
            web_dark: self.web_dark,
            dark_override: cfg.dark,
            unlock: cfg.unlock,
            css: cfg.css,
            lists: match sh.source {
                eve_shield::Source::Lists => "EasyList · EasyPrivacy".into(),
                eve_shield::Source::Fallback => "기본 목록 (전체 목록을 받는 중)".into(),
            },
            logins: saved.len(),
            hidden: cfg.hide.len(),
            font: cfg.font.key().to_string(),
            hue: cfg.hue,
            host,
        };
        // 비밀번호 칸이 있는 페이지이고, 주소가 그때와 같으면 채우기를 보여 준다
        let on_login_page = page.and_then(|p| self.login_pages.get(&p)).is_some_and(|u| u == url);
        let fill = if on_login_page && self.pending_login.is_none() { saved } else { Vec::new() };
        let passwords = self
            .vault
            .as_ref()
            .map(|v| v.entries().iter().map(|e| (e.origin.clone(), e.username.clone())).collect())
            .unwrap_or_default();
        (Some(site), fill, passwords)
    }

    /// 포커스된 로그인 칸 아래 추천 목록 (지금 보는 페이지이고 주소가 그대로일 때만)
    fn login_menu(&self, page: Option<PageId>, url: &str) -> Option<eve_ui::LoginMenu> {
        let (id, at, kind, r) = self.field_hint.as_ref()?;
        if Some(*id) != page || at != url || self.pending_login.is_some() {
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
        let (Some(p), Some(v)) = (self.active_page(), &self.vault) else { return };
        let Some(url) = self.page_url(p) else { return };
        let Some(origin) = eve_vault::origin_of(&url) else { return };
        let Some(e) = v.find(&origin).get(i).copied() else { return };
        let js = sitejs::fill_js(&e.username, &e.password);
        self.pages.engine.eval(p, &js);
    }
}

fn local_time() -> LocalTime {
    // OS의 시간대로 (jiff는 시간대 데이터를 OS에서 읽는다)
    let n = jiff::Zoned::now();
    let u = |v: i8| v.max(0) as u32;
    LocalTime {
        month: u(n.month()),
        day: u(n.day()),
        weekday: u(n.weekday().to_monday_zero_offset()),
        hour: u(n.hour()),
        minute: u(n.minute()),
        second: u(n.second()),
    }
}

/// 페이지 화면을 그린다 (엔진의 텍스처를 그대로, 창 유리면 모서리를 둥글게). 아직 화면이 없으면 흰 바탕
fn paint_page_tex(ui: &mut egui::Ui, tex: Option<(egui::TextureId, [u32; 2])>, rect: egui::Rect, corner: f32) {
    if !rect.is_positive() {
        return;
    }
    let r = egui::CornerRadius::same(corner.round().clamp(0.0, 255.0) as u8);
    match tex {
        Some((id, _)) => {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            let shape = egui::epaint::RectShape::filled(rect, r, egui::Color32::WHITE).with_texture(id, uv);
            ui.painter().add(shape);
        }
        None => {
            ui.painter().rect_filled(rect, r, egui::Color32::WHITE);
        }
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

/// 새 페이지를 미리보기 카드로 열까 (팝업은 창 대신 페이지 위 카드로, 이미 카드가 있으면 탭으로).
/// 카드에서 페이지가 `window.close()`하면 카드가 닫히고, 카드의 "탭으로"로 옮길 수 있다
fn new_page_in_peek(kind: OpenKind, peek_open: bool) -> bool {
    matches!(kind, OpenKind::Window | OpenKind::Popup) && !peek_open
}

fn map_mouse_button(b: winit::event::MouseButton) -> Option<eve_engine::MouseButton> {
    Some(match b {
        winit::event::MouseButton::Left => eve_engine::MouseButton::Left,
        winit::event::MouseButton::Right => eve_engine::MouseButton::Right,
        winit::event::MouseButton::Middle => eve_engine::MouseButton::Middle,
        _ => return None,
    })
}

fn map_cursor(c: CursorKind) -> CursorIcon {
    match c {
        CursorKind::Default => CursorIcon::Default,
        CursorKind::Pointer => CursorIcon::Pointer,
        CursorKind::Text => CursorIcon::Text,
        CursorKind::Wait => CursorIcon::Wait,
        CursorKind::Move => CursorIcon::Move,
        CursorKind::ResizeEw => CursorIcon::EwResize,
        CursorKind::ResizeNs => CursorIcon::NsResize,
        CursorKind::NotAllowed => CursorIcon::NotAllowed,
        CursorKind::Grab => CursorIcon::Grab,
        CursorKind::Grabbing => CursorIcon::Grabbing,
        CursorKind::Crosshair => CursorIcon::Crosshair,
        CursorKind::Help => CursorIcon::Help,
    }
}

/// 앱의 엔진 설정: 쿠키·캐시는 프로필의 `engine` 폴더 (프로필이 없으면 임시 폴더), CEF 파일은 `CEF_PATH` 또는 실행 파일 옆.
/// 탭별 JS 메모리는 크롬 기본값(뭉갠 값)을 쓴다: 정밀 값(`enable-precise-memory-info`)은 사이트가 지문 수집에 쓸 수 있다
fn engine_config(profile: Option<&std::path::Path>) -> CefConfig {
    let dir = profile
        .map(|d| d.join("engine"))
        .unwrap_or_else(|| std::env::temp_dir().join(format!("eve-engine-{}", std::process::id())));
    let mut cfg = CefConfig::new(dir);
    cfg.cef_dir = std::env::var_os("CEF_PATH").map(PathBuf::from);
    // 측정 실험용 (`tools/bench/compare.py --diag-app`): EVE_EXTRA_SWITCHES, EVE_FRAME_RATE
    cfg.apply_diagnostics_from_env();
    cfg
}

/// 크로미움 샌드박스를 끌지: 루트로 도는 컨테이너·CI, 또는 `EVE_NO_SANDBOX`가 있을 때만
fn no_sandbox() -> bool {
    if std::env::var_os("EVE_NO_SANDBOX").is_some() {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        if std::fs::metadata("/proc/self").map(|m| m.uid() == 0).unwrap_or(false) {
            return true;
        }
    }
    false
}

#[derive(Debug)]
struct Wake;

/// `--smoke`: 페이지 화면이 합성되는지 → 최소화하면 화면을 부르지 않는지 → 되돌리면 다시 그리는지 →
/// 광고 차단·다크 (같은 폴더의 `ads.html`) → 탭 재우기·깨우기 → … → 다운로드 → 꾸미기
struct Smoke {
    /// 시험 페이지 주소 (`ads.html`은 그 옆)
    url: String,
    started: Instant,
    stage: SmokeStage,
    code: Option<i32>,
}

#[derive(Debug)]
enum SmokeStage {
    WaitPage,
    Minimized(Instant),
    /// 되돌린 시각과 그때까지 받은 화면 수
    Restored(Instant, u64),
    /// 광고 페이지를 다 불러오길 기다린다 (그 탭 번호)
    Ads(TabId, Instant),
    /// 페이지가 본 다크 모드 답을 기다린다
    Dark(TabId, agent::Slot),
    /// 새 탭을 열고 광고 탭을 재운 뒤, 다시 깨워 다 불러오길 기다린다
    Wake(TabId, Instant),
    /// 전체 화면을 요청하고 들어갔는지, 끝낸 뒤 돌아왔는지 (true: 들어갔음)
    Fullscreen(TabId, bool),
    /// 화면 속 화면: 영상 페이지를 다 불러오길 기다린다
    PipLoad(TabId, Instant),
    /// PiP를 열어 달라고 했다
    PipOpen(Instant),
    /// 새 탭으로 바꾼 뒤 PiP가 그린 화면 수를 센다 (시작 때의 수)
    PipCount(u64, Instant),
    /// 스스로 파일을 내려받는 페이지를 열고 다 받길 기다린다
    Download(Instant),
    /// 설정 창을 열고 한 장 그린 뒤 꾸미기를 확인한다
    Customize(Instant),
    /// 시험 확장의 명령을 보내고 탭이 늘길 기다린다 (보낸 시각, 그때의 탭 수)
    Extensions(Instant, usize),
    /// OS 엔진 탭: 시험 페이지를 OS 엔진으로 열고 제목이 오길 기다린다 (그 탭, 연 시각)
    OsEngine(TabId, Instant),
    /// 사이트 부스트: 시험 페이지를 다 불러오길 기다린다 → 고르기 시작, 요소를 누른다
    BoostLoad(TabId, Instant),
    /// 누른 요소가 숨김 목록에 들어오길 기다린다 (그러고 다시 불러온다)
    BoostPick(TabId, Instant),
    /// 다시 불러온 뒤 숨긴 요소가 정말 안 보이는지 페이지에 묻는다
    BoostReload(TabId, Instant),
    BoostCheck(TabId, agent::Slot),
    /// AI 정리에 보낼 구조 요약을 실제 페이지에서 읽는다
    BoostOutline(agent::Slot),
    /// 읽기 모드: 시험 글을 다 불러오길 기다린다 → 읽기 모드를 연다
    ReaderLoad(TabId, Instant),
    /// 읽기 모드가 열렸다는 신호를 기다린다
    ReaderOpen(TabId, Instant),
    /// 덮개 안을 확인한다
    ReaderCheck(TabId, agent::Slot),
    /// 닫혔다는 신호를 기다린다
    ReaderClose(TabId, Instant),
    /// 글자 고르기 칩: 글을 고르면 칩이 뜨고, 칩 신호로 검색 탭이 열리길 기다린다
    Pick(Instant),
    /// 옆 패널: 고정한 웹 패널 페이지의 제목이 오길 기다린다
    SideOpen(Instant),
    /// 옆 패널을 닫고 웹 패널 페이지가 닫히길 기다린다
    SideClose(Instant),
    /// 끌어서 검색: 제목 글을 고르고 그 자리를 받는다
    DragProbe(TabId, agent::Slot),
    /// 고른 글을 눌러 아래로 끈다 (페이지, 시작 자리, 몇 번째 이동, 시작 시각)
    DragMove(PageId, (f32, f32), u32, Instant),
    /// 놓은 뒤 검색 탭이 열리길 기다린다
    DragWait(Instant),
    /// 위험한 사이트 경고: 시험으로 넣은 `localhost`를 연 탭에 경고가 뜨길 기다린다
    GuardWarn(TabId, Instant),
    /// "위험을 알고 계속" 뒤 그 탭의 페이지 제목이 오길 기다린다
    GuardProceed(TabId, Instant),
    /// 멈춘 탭: `chrome://crash`로 렌더러를 죽이고 멈춤 표시를 기다린다
    CrashWait(TabId, Instant),
    /// "다시 불러오기" 뒤 페이지 제목이 다시 오길 기다린다
    CrashReload(TabId, Instant),
    /// 페이지를 오른쪽 클릭해 Eve의 메뉴가 열리길 기다린다
    MenuWait(TabId, Instant, Instant),
}

impl Smoke {
    fn new(url: String) -> Smoke {
        Smoke { url, started: Instant::now(), stage: SmokeStage::WaitPage, code: None }
    }

    fn sibling(&self, name: &str) -> String {
        match self.url.rfind('/') {
            Some(i) => format!("{}/{name}", &self.url[..i]),
            None => name.to_string(),
        }
    }
}

impl Browser {
    /// 연기 시험: 탭 셋을 열어 끌기 대신 같은 명령으로 순서 바꾸기·쌓기·페이지에 놓아 분할을 하고,
    /// 배치를 저장 → 타일 풀기 → 다시 열기 (열린 탭을 다시 쓴다)
    fn smoke_stack_layout(&mut self) -> Result<(), String> {
        let n0 = self.tabs.len();
        let base = self.smoke.as_ref().map(|s| s.sibling("hello.html")).unwrap_or_default();
        for k in ["a", "b", "c"] {
            let url = Url::parse(&format!("{base}#{k}")).map_err(|e| e.to_string())?;
            self.new_tab(url);
        }
        let ends = |b: &Browser, i: usize, k: &str| b.tabs.get(i).is_some_and(|t| t.url.ends_with(&format!("#{k}")));
        let _ = self.apply(Action::MoveTab { from: n0 + 2, to: n0 });
        if !(ends(self, n0, "c") && ends(self, n0 + 1, "a") && ends(self, n0 + 2, "b")) {
            return Err("탭 순서가 바뀌지 않음".into());
        }
        let _ = self.command(Command::StackTabs { from: n0 + 1, onto: n0 });
        let (s0, s1) = (self.tabs[n0].stack, self.tabs[n0 + 1].stack);
        if s0.is_none() || s0 != s1 || self.tabs[n0 + 2].stack.is_some() {
            return Err(format!("쌓기가 이상함: {s0:?} {s1:?}"));
        }
        println!("stack ok");
        self.activate(n0);
        let _ = self.command(Command::DropOnPage { tab: n0 + 2, side: eve_ui::command::Side::Right });
        let want = vec![self.tabs[n0].id, self.tabs[n0 + 2].id];
        if self.tiles != want {
            return Err(format!("페이지에 놓아 분할하지 못함: {:?}", self.tiles));
        }
        let _ = self.command(Command::SaveLayout("smoke".into()));
        let k =
            self.spaces[self.cur_space].layouts.iter().position(|l| l.name == "smoke").ok_or("배치를 저장하지 못함")?;
        let _ = self.command(Command::Untile);
        let count = self.tabs.len();
        let _ = self.command(Command::OpenLayout(k));
        if self.tiles != want || self.tabs.len() != count {
            return Err(format!("배치를 다시 열지 못함: {:?}, 탭 {count}→{}", self.tiles, self.tabs.len()));
        }
        let _ = self.command(Command::Untile);
        println!("layout ok");
        Ok(())
    }

    /// 연기 시험: 시험 페이지에서 메모를 더해 파일에 저장되는지 보고, 그 페이지를 옆 패널에 고정해 연다
    fn smoke_side_start(&mut self) -> Result<(), String> {
        let i = self.tabs.iter().position(|t| t.url.contains("hello.html")).ok_or("시험 페이지 탭이 없음")?;
        self.activate(i);
        let _ = self.command(Command::AddNote("연기 시험 메모\n둘째 줄".into()));
        self.save_notes(true);
        let saved = self.dir.as_deref().and_then(|d| settings::read(d, "notes.txt")).unwrap_or_default();
        if !(saved.contains("연기 시험 메모\\n둘째 줄") && saved.contains("hello.html")) {
            return Err(format!("메모가 파일에 저장되지 않음: {saved:?}"));
        }
        println!("notes ok");
        let _ = self.command(Command::PinWebPanel);
        if !(self.chrome.ai.open && matches!(self.chrome.ai.pane, eve_ui::side::SidePane::Web(_))) {
            return Err("웹 패널을 고정해 열지 못함".into());
        }
        Ok(())
    }
}

/// 연기 시험: 본문 첫 문단을 고르고 마우스를 뗀다. 칩이 뜨면 칩과 같은 검색 신호를 보낸다
const PICK_PROBE_JS: &str = "(function(){var p=document.querySelector('article p');var r=document.createRange();\
r.selectNodeContents(p);var s=getSelection();s.removeAllRanges();s.addRange(r);\
p.dispatchEvent(new MouseEvent('mouseup',{bubbles:true,button:0}));\
setTimeout(function(){console.log(document.getElementById('eve-pick')?'__eve_pick__:search:eve%20smoke':'smoke-nochip');},100);})()";

/// 연기 시험: 제목 글을 고르고 그 가운데 자리(CSS 픽셀)를 "x,y"로 돌려준다
const DRAG_PROBE_JS: &str = "(function(){var h=document.querySelector('h1');var s=getSelection();\
s.removeAllRanges();var r=document.createRange();r.selectNodeContents(h);s.addRange(r);\
var b=r.getBoundingClientRect();return Math.round(b.left+b.width/2)+','+Math.round(b.top+b.height/2);})()";

/// 연기 시험: 읽기 모드 덮개 안을 센다
const READER_PROBE_JS: &str = "(function(){var r=document.getElementById('eve-reader');if(!r||!r.shadowRoot)return 'none';\
var d=r.shadowRoot.querySelector('.doc');var a=[].slice.call(d.querySelectorAll('a'));\
return 'p'+d.querySelectorAll('p').length+' ad'+(d.textContent.indexOf('광고입니다')>=0?1:0)+\
' share'+(d.textContent.indexOf('공유하기')>=0?1:0)+' script'+d.querySelectorAll('script').length+\
' js'+a.filter(function(x){return (x.getAttribute('href')||'').indexOf('javascript')===0;}).length+\
' on'+d.querySelectorAll('[onclick]').length+' safe'+a.filter(function(x){return /done\\.html$/.test(x.href);}).length;})()";

const SMOKE_TIMEOUT: Duration = Duration::from_secs(60);
/// 연기 시험 확장 id
const SMOKE_EXT: &str = "smoke-ext";
/// `tests/pages/download.txt`의 내용
const SMOKE_DOWNLOAD_BODY: &str = "eve download smoke\n";

impl Browser {
    /// 연기 시험 꾸미기: 둥글게 → 내보내기 → 기본값 → 가져오기로 둥글게 돌아오는지
    fn smoke_customize(&mut self) -> Result<(), String> {
        use eve_ui::tokens::{Corners, Style, radius, style};
        if self.settings_open.is_none() || self.settings_view().is_none() {
            return Err("설정 창이 열리지 않음".into());
        }
        let _ = self.command(Command::SetStyle(Style { corners: Corners::Round, ..style() }));
        if radius::control() != 12 {
            return Err(format!("둥글게 했는데 모서리 {}", radius::control()));
        }
        let path = self.theme_export().ok_or("내보내기 실패")?;
        let text = std::fs::read_to_string(&path).map_err(|e| format!("내보낸 파일 {path:?}: {e}"))?;
        if crate::themefile::ThemeFile::from_text(&text).style.corners != Corners::Round {
            return Err(format!("내보낸 파일에 모서리가 없음: {text}"));
        }
        let _ = self.command(Command::ResetLook);
        if radius::control() != 8 {
            return Err(format!("기본값인데 모서리 {}", radius::control()));
        }
        let _ = self.command(Command::ThemeImport(path.to_string_lossy().into_owned()));
        if radius::control() != 12 {
            return Err(format!("가져왔는데 모서리 {}", radius::control()));
        }
        let _ = self.command(Command::CloseSettings);
        if self.settings_open.is_some() {
            return Err("설정 창이 닫히지 않음".into());
        }
        Ok(())
    }

    /// 연기 시험 모드면 그 결과 (끝나지 않았으면 실패로 본다)
    fn smoke_code(&self) -> Option<i32> {
        self.smoke.as_ref().map(|s| s.code.unwrap_or(1))
    }

    /// 위험한 사이트 경고 시험: 시험 중에만 `localhost`를 피싱 목록에 넣고 같은 시험 페이지를 그 이름으로 연다
    fn smoke_guard_start(&mut self) -> Flow {
        let Some(url) = self.smoke.as_ref().map(|sm| sm.sibling("hello.html").replace("127.0.0.1", "localhost")) else {
            return Flow::Exit;
        };
        let Ok(u) = Url::parse(&url) else {
            println!("guard skipped (시험 주소가 아님: {url})");
            return self.smoke_os_start();
        };
        if u.host_str() != Some("localhost") {
            println!("guard skipped (시험 주소가 127.0.0.1이 아님)");
            return self.smoke_os_start();
        }
        // 뒤에서 받는 새 목록이 시험 항목을 덮지 않게 받기를 놓는다
        self.guard.update = None;
        if let Ok(mut g) = self.guard.list.write() {
            g.add_for_test("localhost", eve_shield::guard::Threat::Phishing);
        }
        self.new_tab(u);
        let id = self.tabs[self.active].id;
        if let Some(sm) = self.smoke.as_mut() {
            sm.stage = SmokeStage::GuardWarn(id, Instant::now());
        }
        self.window.request_redraw();
        Flow::Continue
    }

    /// 오른쪽 클릭 메뉴 시험: 페이지 빈 곳을 오른쪽 클릭한다
    fn smoke_menu_start(&mut self, id: TabId) -> Flow {
        if self.pages.page(id).is_none() {
            eprintln!("smoke: 메뉴 시험할 페이지가 없음");
            return Flow::Exit;
        }
        if let Some(sm) = self.smoke.as_mut() {
            // 첫 클릭은 잠시 뒤에 (다시 불러온 페이지가 그려지고 입력을 받을 때까지)
            sm.stage = SmokeStage::MenuWait(id, Instant::now(), Instant::now());
        }
        Flow::Continue
    }

    fn smoke_right_click(&mut self, id: TabId) {
        let Some(p) = self.pages.page(id) else { return };
        let mods = Default::default();
        let (x, y) = (40.0, 40.0);
        // 사람이 누를 때처럼 페이지에 포커스를 준 뒤 누른다
        self.focus_page(Some(p), true);
        self.pages.engine.send_input(p, InputEvent::MouseMove { x, y, mods });
        for down in [true, false] {
            let ev = InputEvent::MouseButton { x, y, button: eve_engine::MouseButton::Right, down, clicks: 1, mods };
            self.pages.engine.send_input(p, ev);
        }
    }

    /// 연기 시험 마지막: OS 엔진 탭 (쓸 수 없는 OS면 건너뛰고 끝)
    fn smoke_os_start(&mut self) -> Flow {
        if !eve_osweb::supported() {
            println!("osweb skipped");
            if let Some(sm) = self.smoke.as_mut() {
                sm.code = Some(0);
            }
            return Flow::Exit;
        }
        let Some(url) = self.smoke.as_ref().and_then(|sm| Url::parse(&sm.sibling("hello.html")).ok()) else {
            return Flow::Exit;
        };
        self.new_tab(url);
        let id = self.tabs[self.active].id;
        let _ = self.command(Command::OpenInOsEngine);
        if !self.tabs[self.active].os_live {
            eprintln!("smoke: OS 엔진 탭을 열지 못함 ({:?})", self.note.as_ref().map(|n| &n.0));
            return Flow::Exit;
        }
        if let Some(sm) = self.smoke.as_mut() {
            sm.stage = SmokeStage::OsEngine(id, Instant::now());
        }
        Flow::Continue
    }
    /// 그릴 때마다 연기 시험을 한 단계씩
    fn smoke_step(&mut self) -> Flow {
        let Some(sm) = self.smoke.as_ref() else { return Flow::Continue };
        if sm.started.elapsed() > SMOKE_TIMEOUT {
            eprintln!("smoke: {}초 안에 끝나지 않음", SMOKE_TIMEOUT.as_secs());
            // 어디서 멈췄는지: 단계와 화면 박자를 멈추게 하는 창 상태
            eprintln!(
                "smoke 상태: {:?}, 받은 화면 {}, 가려짐 {}, 최소화 {:?}, 크기 {:?}, 다음 화면 {:?}",
                sm.stage,
                self.frames_seen,
                self.occluded,
                self.window.is_minimized(),
                self.window.inner_size(),
                self.frames.next_at().map(|t| t.saturating_duration_since(Instant::now()))
            );
            return Flow::Exit;
        }
        let page = self.active_page();
        let rs = self.painter.render_state();
        let shot = page.and_then(|p| self.compose.snapshot(p, rs.as_ref().map(|r| (&r.device, &r.queue))));
        let drawn = shot.as_ref().is_some_and(|img| {
            let first = img.get_pixel(0, 0);
            img.pixels().any(|p| p != first)
        });
        let sm = self.smoke.as_mut().expect("위에서 확인");
        match sm.stage {
            SmokeStage::WaitPage if drawn => {
                let img = shot.expect("drawn");
                println!("smoke ok {}x{}", img.width(), img.height());
                sm.stage = SmokeStage::Minimized(Instant::now());
                self.window.set_minimized(true);
            }
            // 창 관리자가 없는 환경(Xvfb)은 최소화가 되지 않는다: 흉내 내고 1초 더 본다
            SmokeStage::Minimized(t)
                if t.elapsed() > Duration::from_secs(1)
                    && !self.force_paused
                    && self.window.is_minimized() != Some(true) =>
            {
                println!("(최소화를 지원하지 않는 화면: 흉내 낸다)");
                self.force_paused = true;
                sm.stage = SmokeStage::Minimized(Instant::now());
            }
            SmokeStage::Minimized(t) if t.elapsed() > Duration::from_secs(1) => {
                if self.frames.next_at().is_some() {
                    eprintln!("smoke: 최소화했는데 화면을 부른다");
                    return Flow::Exit;
                }
                println!("paused while minimized ok");
                sm.stage = SmokeStage::Restored(Instant::now(), self.frames_seen);
                self.window.set_minimized(false);
                // 사용자가 Dock·작업 표시줄에서 되돌리면 앱이 앞으로 온다. macOS는 비활성 앱의 창을 되돌려도 가려진 채였다
                self.window.focus_window();
                self.force_paused = false;
                self.frames.activity(Instant::now());
            }
            // 되돌린 뒤 엔진이 새 화면을 보내야 한다 (최소화 전 화면이 남아 있는 것만으로는 안 된다)
            SmokeStage::Restored(t, seen)
                if drawn && self.frames_seen > seen && t.elapsed() > Duration::from_millis(500) =>
            {
                println!("redraw after restore ok");
                // 광고 차단과 다크: 같은 탭에서 광고 페이지를 연다
                let ads = sm.sibling("ads.html");
                let tab = self.tabs[self.active].id;
                sm.stage = SmokeStage::Ads(tab, Instant::now());
                self.web_dark = true;
                if let Some(p) = self.active_page() {
                    self.pages.engine.load(p, &ads);
                }
            }
            SmokeStage::Ads(tab, t) if t.elapsed() > Duration::from_secs(1) => {
                let loaded = self.pages.state(tab).is_some_and(|s| !s.loading && s.url.ends_with("ads.html"));
                if loaded {
                    let page = self.pages.page(tab);
                    let blocked = page.and_then(|p| self.blocked.lock().ok()?.get(&p).copied()).unwrap_or(0);
                    if blocked < 2 {
                        eprintln!("smoke: 광고 요청을 {blocked}개만 막았다 (2개여야 한다)");
                        return Flow::Exit;
                    }
                    println!("ad blocking ok ({blocked} blocked)");
                    let slot: agent::Slot = Default::default();
                    self.pages.eval(
                        tab,
                        "matchMedia('(prefers-color-scheme: dark)').matches",
                        Reply::Slot(slot.clone()),
                    );
                    sm.stage = SmokeStage::Dark(tab, slot);
                }
            }
            SmokeStage::Dark(tab, ref slot) => {
                let got = slot.borrow_mut().take();
                if let Some(r) = got {
                    if r.as_deref() != Ok("true") {
                        eprintln!("smoke: 다크 모드인데 페이지가 본 값: {r:?}");
                        return Flow::Exit;
                    }
                    println!("dark mode ok");
                    // 새 탭을 열면 광고 탭은 뒤로 간다 (떠나며 썸네일을 남긴다). 그 탭을 재운다
                    let hello = sm.url.clone();
                    sm.stage = SmokeStage::Wake(tab, Instant::now());
                    self.new_tab(Url::parse(&hello).expect("시험 주소"));
                    let slept = self.sleep_tab(tab);
                    let i = self.index_of(tab).expect("광고 탭");
                    let t = &self.tabs[i];
                    if !slept || self.pages.page(tab).is_some() || t.thumb.is_none() {
                        eprintln!("smoke: 재우지 못함 (재움 {slept}, 썸네일 {})", t.thumb.is_some());
                        return Flow::Exit;
                    }
                    println!("sleep ok (thumbnail {} bytes)", t.thumb.as_ref().map_or(0, |j| j.len()));
                    self.activate(i);
                }
            }
            SmokeStage::Wake(tab, t) if t.elapsed() > Duration::from_millis(500) => {
                let woke = self.pages.state(tab).is_some_and(|s| !s.loading && s.url.ends_with("ads.html"));
                if woke {
                    println!("wake ok");
                    // 전체 화면: 페이지가 요청하면 창이 전체 화면이 되고 UI 없이 그 페이지만, Esc와 같은 끝내기로 돌아온다
                    sm.stage = SmokeStage::Fullscreen(tab, false);
                    self.run_js(self.pages.page(tab), "document.documentElement.requestFullscreen()");
                }
            }
            SmokeStage::Fullscreen(tab, false) => {
                if let Some(p) = self.fullscreen.filter(|p| Some(*p) == self.pages.page(tab)) {
                    println!("fullscreen ok");
                    sm.stage = SmokeStage::Fullscreen(tab, true);
                    self.pages.engine.exit_fullscreen(p);
                }
            }
            SmokeStage::Fullscreen(tab, true) if self.fullscreen.is_none() => {
                println!("fullscreen exit ok");
                // 화면 속 화면: 같은 탭에서 영상 페이지를 연다
                let url = sm.sibling("pip.html");
                sm.stage = SmokeStage::PipLoad(tab, Instant::now());
                if let Some(p) = self.pages.page(tab) {
                    self.pages.engine.load(p, &url);
                }
            }
            SmokeStage::PipLoad(tab, t) if t.elapsed() > Duration::from_secs(1) => {
                let loaded = self.pages.state(tab).is_some_and(|s| !s.loading && s.url.ends_with("pip.html"));
                if loaded {
                    sm.stage = SmokeStage::PipOpen(Instant::now());
                    self.toggle_pip();
                }
            }
            SmokeStage::PipOpen(t) => {
                if let Some(p) = self.pip.as_ref() {
                    // 다른 탭으로 가도 PiP는 계속 그려야 한다
                    sm.stage = SmokeStage::PipCount(p.painted, Instant::now());
                    let hello = sm.url.clone();
                    self.new_tab(Url::parse(&hello).expect("시험 주소"));
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 화면 속 화면이 열리지 않음 ({:?})", self.note.as_ref().map(|n| &n.0));
                    return Flow::Exit;
                }
            }
            // 탭을 바꿔도 PiP가 멈추지 않는지만 본다. 몇 장인지는 GPU 없는 CI 가상 머신에서 들쭉날쭉해(2~30장) 따지지 않는다
            SmokeStage::PipCount(n0, t) if t.elapsed() >= Duration::from_secs(2) => {
                let n = self.pip.as_ref().map_or(0, |p| p.painted) - n0;
                if n == 0 {
                    eprintln!("smoke: 탭을 바꾼 뒤 2초 동안 화면 속 화면이 한 장도 그리지 않았다");
                    return Flow::Exit;
                }
                println!("pip ok ({n} frames in 2s)");
                sm.stage = SmokeStage::Download(Instant::now());
                let page = sm.sibling("download.html");
                self.close_pip();
                self.new_tab(Url::parse(&page).expect("시험 주소"));
            }
            SmokeStage::Download(t) => {
                let done = self.dl.items.iter().find(|it| it.status == crate::downloads::Status::Done).cloned();
                if let Some(it) = done {
                    let body = it.path.as_deref().and_then(|p| std::fs::read_to_string(p).ok());
                    let logged = self.dir.as_deref().and_then(|d| settings::read(d, "downloads.txt"));
                    if body.as_deref() != Some(SMOKE_DOWNLOAD_BODY) {
                        eprintln!("smoke: 받은 파일 내용이 다름 ({:?}: {body:?})", it.path);
                        return Flow::Exit;
                    }
                    if !logged.is_some_and(|l| l.contains(&it.name)) {
                        eprintln!("smoke: 다운로드 기록에 {}이 없음", it.name);
                        return Flow::Exit;
                    }
                    println!("download ok ({})", it.name);
                    sm.stage = SmokeStage::Customize(Instant::now());
                    let _ = self.command(Command::OpenSettings(Some(eve_ui::SettingsPage::Look)));
                } else if t.elapsed() > Duration::from_secs(15) {
                    eprintln!("smoke: 15초 안에 다운로드가 끝나지 않음 ({:?})", self.dl.items);
                    return Flow::Exit;
                }
            }
            SmokeStage::Customize(t) if t.elapsed() > Duration::from_millis(500) => {
                if let Err(e) = self.smoke_customize() {
                    eprintln!("smoke: 꾸미기 — {e}");
                    return Flow::Exit;
                }
                println!("customize ok");
                let page = self.smoke.as_ref().map(|sm| sm.sibling("hello.html")).unwrap_or_default();
                let code = format!(
                    "eve.on('start', () => {{ eve.commands.add('t', '시험'); eve.storage.set('n', 1); }});\n\
                     eve.on('command', () => eve.tabs.open({}));",
                    serde_json::Value::String(page)
                );
                let spec = eve_ext::Spec {
                    id: SMOKE_EXT.into(),
                    name: "연기 시험".into(),
                    code,
                    perms: vec!["ui".into(), "storage".into(), "tabs.write".into()],
                };
                if let Err(e) = self.ext_host.load(spec, serde_json::Value::Null) {
                    eprintln!("smoke: 확장을 올리지 못함 — {e}");
                    return Flow::Exit;
                }
                if !self.ext_bar().is_some_and(|v| v.commands.iter().any(|(x, id, _)| x == SMOKE_EXT && id == "t")) {
                    eprintln!("smoke: 확장 명령이 팔레트에 없음");
                    return Flow::Exit;
                }
                let n = self.tabs.len();
                let _ = self.command(Command::ExtCommand { ext: SMOKE_EXT.into(), id: "t".into() });
                if let Some(sm) = self.smoke.as_mut() {
                    sm.stage = SmokeStage::Extensions(Instant::now(), n);
                }
            }
            SmokeStage::Extensions(t, n) => {
                let stored = self
                    .dir
                    .as_deref()
                    .map(|d| exts::read_data(&exts::data_path(d, SMOKE_EXT)))
                    .is_some_and(|v| v == serde_json::json!({ "n": 1 }));
                if self.tabs.len() > n && stored {
                    self.ext_forget(SMOKE_EXT);
                    if self.ext_bar().is_some() {
                        eprintln!("smoke: 내린 확장의 UI가 남음");
                        return Flow::Exit;
                    }
                    println!("extensions ok");
                    let Some(url) = self.smoke.as_ref().and_then(|sm| Url::parse(&sm.sibling("boost.html")).ok())
                    else {
                        return Flow::Exit;
                    };
                    self.new_tab(url);
                    let id = self.tabs[self.active].id;
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::BoostLoad(id, Instant::now());
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 확장이 탭을 열지 않음 (탭 {} → {}, 저장 {stored})", n, self.tabs.len());
                    return Flow::Exit;
                }
            }
            SmokeStage::BoostLoad(id, t) => {
                let loaded = self.pages.state(id).is_some_and(|s| !s.loading && s.url.ends_with("boost.html"));
                if loaded && t.elapsed() > Duration::from_millis(300) {
                    let _ = self.command(Command::ZapStart);
                    if self.zapping != Some(id) {
                        eprintln!("smoke: 요소 고르기를 시작하지 못함 ({:?})", self.note.as_ref().map(|n| &n.0));
                        return Flow::Exit;
                    }
                    // 고르기 중 누르면 링크로 가지 않고 숨김 신호가 와야 한다
                    self.run_js(self.pages.page(id), "document.querySelector('#promo a').click()");
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::BoostPick(id, Instant::now());
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 부스트 시험 페이지를 불러오지 못함");
                    return Flow::Exit;
                }
            }
            SmokeStage::BoostPick(id, t) => {
                let host = self.active_host();
                let hidden = self.sites.get(&host).map(|c| c.hide.clone()).unwrap_or_default();
                if !hidden.is_empty() {
                    if self.pages.state(id).is_some_and(|s| !s.url.ends_with("boost.html")) {
                        eprintln!("smoke: 고르기 중 링크로 이동함");
                        return Flow::Exit;
                    }
                    let _ = self.command(Command::ZapEnd);
                    println!("boost pick {}", hidden.join(", "));
                    self.reload_active();
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::BoostReload(id, Instant::now());
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 고른 요소가 숨김 목록에 들어오지 않음");
                    return Flow::Exit;
                }
            }
            SmokeStage::BoostReload(id, t) => {
                let loaded = self.pages.state(id).is_some_and(|s| !s.loading);
                if loaded && t.elapsed() > Duration::from_millis(500) {
                    let slot = agent::js_slot(
                        &mut self.pages,
                        id,
                        "(function(){var a=document.querySelector('#promo a'),b=document.getElementById('keep');\
return getComputedStyle(a).display+','+getComputedStyle(b).display;})()",
                    );
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::BoostCheck(id, slot);
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 다시 불러오지 못함");
                    return Flow::Exit;
                }
            }
            SmokeStage::BoostCheck(id, ref slot) => {
                let got = slot.borrow_mut().take();
                if let Some(r) = got {
                    if r.as_deref() != Ok("none,block") {
                        eprintln!("smoke: 다시 불러온 뒤 숨김이 맞지 않음: {r:?}");
                        return Flow::Exit;
                    }
                    let _ = self.command(Command::UnhideAll);
                    if self.sites.contains_key(&self.active_host()) {
                        eprintln!("smoke: 모두 보이기 뒤에도 사이트 설정이 남음");
                        return Flow::Exit;
                    }
                    println!("boost ok");
                    let slot = agent::js_slot(&mut self.pages, id, sitejs::OUTLINE_JS);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::BoostOutline(slot);
                    }
                }
            }
            SmokeStage::BoostOutline(ref slot) => {
                let got = slot.borrow_mut().take();
                if let Some(r) = got {
                    match r {
                        Ok(o) if o.contains("#promo") && o.contains("#keep") => {
                            println!("boost outline ok ({} lines)", o.lines().count());
                        }
                        other => {
                            eprintln!("smoke: 구조 요약이 이상함: {other:?}");
                            return Flow::Exit;
                        }
                    }
                    let Some(url) = self.smoke.as_ref().and_then(|sm| Url::parse(&sm.sibling("article.html")).ok())
                    else {
                        return Flow::Exit;
                    };
                    self.new_tab(url);
                    let id = self.tabs[self.active].id;
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::ReaderLoad(id, Instant::now());
                    }
                }
            }
            SmokeStage::ReaderLoad(id, t) => {
                let loaded = self.pages.state(id).is_some_and(|s| !s.loading && s.url.ends_with("article.html"));
                if loaded && t.elapsed() > Duration::from_millis(300) {
                    let _ = self.command(Command::ToggleReader);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::ReaderOpen(id, Instant::now());
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 시험 글을 불러오지 못함");
                    return Flow::Exit;
                }
            }
            SmokeStage::ReaderOpen(id, t) => {
                if self.reading.contains(&id) {
                    let slot = agent::js_slot(&mut self.pages, id, READER_PROBE_JS);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::ReaderCheck(id, slot);
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 읽기 모드가 열리지 않음 ({:?})", self.note.as_ref().map(|n| &n.0));
                    return Flow::Exit;
                }
            }
            SmokeStage::ReaderCheck(id, ref slot) => {
                let got = slot.borrow_mut().take();
                if let Some(r) = got {
                    // 문단 5개, 광고·공유·스크립트·위험한 링크·onclick 없음, 안전한 링크 있음
                    if r.as_deref() != Ok("p5 ad0 share0 script0 js0 on0 safe1") {
                        eprintln!("smoke: 읽기 모드 내용이 이상함: {r:?}");
                        return Flow::Exit;
                    }
                    let _ = self.command(Command::ToggleReader);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::ReaderClose(id, Instant::now());
                    }
                }
            }
            SmokeStage::ReaderClose(id, t) => {
                if !self.reading.contains(&id) {
                    println!("reader ok");
                    if let Some(p) = self.pages.page(id) {
                        self.run_js(Some(p), PICK_PROBE_JS);
                    }
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::Pick(Instant::now());
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 읽기 모드가 닫히지 않음");
                    return Flow::Exit;
                }
            }
            SmokeStage::Pick(t) => {
                if self.tabs.iter().any(|t| t.url.contains("?q=eve+smoke")) {
                    println!("pick ok");
                    if let Err(e) = self.smoke_stack_layout().and_then(|()| self.smoke_side_start()) {
                        eprintln!("smoke: {e}");
                        return Flow::Exit;
                    }
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::SideOpen(Instant::now());
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 칩 검색 탭이 열리지 않음");
                    return Flow::Exit;
                }
            }
            SmokeStage::SideOpen(t) => {
                let titled = self.pages.state(PANEL_TAB).is_some_and(|s| !s.title.trim().is_empty());
                if self.side_page.is_some() && titled {
                    let _ = self.command(Command::CloseSide);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::SideClose(Instant::now());
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 웹 패널 페이지 제목이 오지 않음");
                    return Flow::Exit;
                }
            }
            SmokeStage::SideClose(t) => {
                if self.side_page.is_none() && self.pages.page(PANEL_TAB).is_none() {
                    println!("side ok");
                    let Some(id) = self.tabs.get(self.active).map(|t| t.id) else { return Flow::Exit };
                    let slot = agent::js_slot(&mut self.pages, id, DRAG_PROBE_JS);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::DragProbe(id, slot);
                    }
                } else if t.elapsed() > Duration::from_secs(5) {
                    eprintln!("smoke: 옆 패널을 닫아도 웹 패널 페이지가 남음");
                    return Flow::Exit;
                }
            }
            SmokeStage::DragProbe(id, ref slot) => {
                let got = slot.borrow_mut().take();
                if let Some(r) = got {
                    let at = r.ok().and_then(|s| {
                        let (x, y) = s.split_once(',')?;
                        Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))
                    });
                    let (Some((x, y)), Some(p)) = (at, self.pages.page(id)) else {
                        eprintln!("smoke: 끌 글의 자리를 받지 못함");
                        return Flow::Exit;
                    };
                    let e = &mut self.pages.engine;
                    e.send_input(p, InputEvent::MouseMove { x, y, mods: Default::default() });
                    let down = InputEvent::MouseButton {
                        x,
                        y,
                        button: eve_engine::MouseButton::Left,
                        down: true,
                        clicks: 1,
                        mods: Default::default(),
                    };
                    e.send_input(p, down);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::DragMove(p, (x, y), 0, Instant::now());
                    }
                }
            }
            SmokeStage::DragMove(p, (x, y), n, t) => {
                // 한 장에 한 걸음씩 아래로 (끌기 시작은 렌더러를 거쳐 늦게 온다)
                let n = n + 1;
                let dy = (n as f32 * 10.0).min(150.0);
                let e = &mut self.pages.engine;
                e.send_input(p, InputEvent::MouseMove { x, y: y + dy, mods: Default::default() });
                if self.drag_now.is_some() && n >= 20 {
                    let up = InputEvent::MouseButton {
                        x,
                        y: y + dy,
                        button: eve_engine::MouseButton::Left,
                        down: false,
                        clicks: 1,
                        mods: Default::default(),
                    };
                    e.send_input(p, up);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::DragWait(Instant::now());
                    }
                } else if self.drag_now.is_none() && t.elapsed() > Duration::from_secs(5) {
                    // 이 환경에서 끌기가 시작되지 않으면 (창 관리자·입력 차이) 건너뛴다
                    println!("drag skipped (끌기가 시작되지 않음)");
                    return self.smoke_guard_start();
                } else if let Some(sm) = self.smoke.as_mut() {
                    sm.stage = SmokeStage::DragMove(p, (x, y), n, t);
                    self.window.request_redraw();
                }
            }
            SmokeStage::DragWait(t) => {
                if self.tabs.iter().any(|t| t.url.contains("Hello")) {
                    println!("drag ok");
                    return self.smoke_guard_start();
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 끌어서 검색 탭이 열리지 않음 (끌기 {:?})", self.drag_now.is_some());
                    return Flow::Exit;
                }
            }
            SmokeStage::GuardWarn(id, t) => {
                let warned = self.tabs.get(self.active).is_some_and(|x| x.id == id) && self.danger_view().is_some();
                if warned {
                    let _ = self.command(Command::DangerProceed);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::GuardProceed(id, Instant::now());
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 위험한 사이트 경고가 뜨지 않음");
                    return Flow::Exit;
                }
            }
            SmokeStage::GuardProceed(id, t) => {
                let titled = self.pages.state(id).is_some_and(|s| s.title.contains("렌더링 확인"));
                if titled && self.danger_view().is_none() {
                    println!("guard ok");
                    // 같은 탭을 멈추게 한다 (렌더러 프로세스를 죽이는 크롬 디버그 주소)
                    if let Some(p) = self.pages.page(id) {
                        self.pages.engine.load(p, "chrome://crash");
                    }
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::CrashWait(id, Instant::now());
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 계속을 눌러도 10초 안에 페이지가 열리지 않음");
                    return Flow::Exit;
                }
            }
            SmokeStage::CrashWait(id, t) => {
                let crashed = self.pages.state(id).is_some_and(|s| s.crashed);
                if crashed && self.tabs.get(self.active).is_some_and(|x| x.id == id) {
                    let _ = self.command(Command::ReloadCrashed);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::CrashReload(id, Instant::now());
                    }
                } else if t.elapsed() > Duration::from_secs(10) {
                    // 이 환경에서 디버그 주소가 막혀 있으면 건너뛴다
                    println!("crash skipped (렌더러가 멈추지 않음)");
                    return self.smoke_os_start();
                }
            }
            SmokeStage::CrashReload(id, t) => {
                let back = self.pages.state(id).is_some_and(|s| !s.crashed && s.title.contains("렌더링 확인"));
                if back {
                    println!("crash ok");
                    return self.smoke_menu_start(id);
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 멈춘 탭을 다시 불러와도 10초 안에 페이지가 오지 않음");
                    return Flow::Exit;
                }
            }
            SmokeStage::MenuWait(id, t, last) => {
                let ok = self.page_menu.as_ref().is_some_and(|m| {
                    m.tab == id
                        && m.view
                            .rows
                            .iter()
                            .any(|r| matches!(r, eve_ui::menu::Row::Item { label, .. } if label == "새로고침"))
                });
                if ok {
                    let _ = self.command(Command::Menu(eve_ui::menu::MenuOp::Close));
                    if self.page_menu.is_some() {
                        eprintln!("smoke: 메뉴가 닫히지 않음");
                        return Flow::Exit;
                    }
                    println!("menu ok");
                    return self.smoke_os_start();
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 오른쪽 클릭 뒤 10초 안에 메뉴가 열리지 않음");
                    return Flow::Exit;
                } else if last.elapsed() > Duration::from_millis(1500) {
                    // 다시 불러온 페이지가 아직 입력을 받지 않았을 수 있다: 다시 누른다
                    self.smoke_right_click(id);
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.stage = SmokeStage::MenuWait(id, t, Instant::now());
                    }
                }
            }
            SmokeStage::OsEngine(id, t) => {
                let Some(i) = self.index_of(id) else {
                    eprintln!("smoke: OS 엔진 탭이 사라짐");
                    return Flow::Exit;
                };
                if self.tabs[i].title.contains("렌더링 확인") {
                    // 되돌리면 크롬 엔진 페이지가 생기고, 웹뷰는 닫히고, 다시 자동으로 바꾸지 않는다
                    self.active = i;
                    let _ = self.command(Command::BackToChrome);
                    let t = &self.tabs[i];
                    if t.os_live || t.page.is_none() || !t.no_auto_os || self.os_views.contains_key(&id) {
                        eprintln!("smoke: 크롬 엔진으로 되돌리지 못함");
                        return Flow::Exit;
                    }
                    println!("osweb ok");
                    if let Some(sm) = self.smoke.as_mut() {
                        sm.code = Some(0);
                    }
                    return Flow::Exit;
                } else if t.elapsed() > Duration::from_secs(10) {
                    eprintln!("smoke: 10초 안에 OS 엔진 탭의 제목이 오지 않음 ({:?})", self.tabs[i].title);
                    return Flow::Exit;
                }
            }
            _ => {}
        }
        self.egui_ctx.request_repaint_after(Duration::from_millis(50));
        Flow::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popups_open_in_the_peek_card_unless_one_is_already_open() {
        assert!(new_page_in_peek(OpenKind::Popup, false));
        assert!(new_page_in_peek(OpenKind::Window, false));
        assert!(!new_page_in_peek(OpenKind::Popup, true), "카드가 이미 있으면 탭으로");
        assert!(!new_page_in_peek(OpenKind::ForegroundTab, false));
        assert!(!new_page_in_peek(OpenKind::BackgroundTab, false));
    }

    #[test]
    fn vsync_is_the_default_and_novsync_is_only_for_diagnosis() {
        assert_eq!(present_mode_from(None), wgpu::PresentMode::AutoVsync);
        assert_eq!(present_mode_from(Some("vsync")), wgpu::PresentMode::AutoVsync);
        assert_eq!(present_mode_from(Some("novsync")), wgpu::PresentMode::AutoNoVsync);
    }

    #[test]
    fn engine_keeps_chrome_privacy_defaults() {
        let cfg = engine_config(Some(std::path::Path::new("/p")));
        assert_eq!(cfg.cache_dir, std::path::Path::new("/p/engine"));
        assert!(cfg.sandbox && cfg.gpu && cfg.external_begin_frame);
        assert!(!cfg.extra_switches.iter().any(|s| s.contains("precise-memory")), "{:?}", cfg.extra_switches);
    }
}
