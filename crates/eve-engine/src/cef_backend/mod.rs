//! 크롬 엔진(CEF) 백엔드 (`docs/superpowers/plans/2026-12-01-cef-engine-foundation.md` Task 4).
//!
//! - CEF는 같은 실행 파일을 렌더러·GPU 프로세스로 다시 실행한다. 그래서 모든 실행 파일의 `main` 첫 줄에서
//!   [`subprocess_dispatch`]를 불러야 한다
//! - 화면 없는(windowless) 모드로만 쓴다. 화면은 그림으로 받아 Eve UI 안에 그린다
//! - CEF의 메시지 루프는 앱이 돌린다 (`external_message_pump`): CEF가 일을 원하면 `waker`를 부르고, 앱은 `pump()`를 부른다
//! - CEF 콜백은 리소스 요청 판단(네트워크 스레드)을 빼면 모두 `pump()`를 부르는 스레드에서 불린다

mod client;
mod dnd;
mod eval;
mod input;
#[cfg(target_os = "macos")]
mod mac_app;
mod render;

pub use render::{FrameStats, MAX_IMPORT_FAILURES, read_rgba};

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use cef::{args::Args, *};

use crate::EngineError;
use crate::api::*;

pub(crate) use client::Shared;

/// 엔진이 깨워 달라고 할 때 부르는 함수 (지연 시간 뒤에 `pump()`를 불러 달라는 뜻)
pub type Waker = Box<dyn Fn(Duration) + Send + Sync>;

/// CEF 설정
#[derive(Clone, Debug)]
pub struct CefConfig {
    /// 쿠키·캐시 폴더
    pub cache_dir: PathBuf,
    /// 화면 갱신 최대 횟수 (초당)
    pub frame_rate: u32,
    /// GPU 공유 텍스처로 화면 받기 (없으면 CPU 그림)
    pub gpu: bool,
    /// 크로미움 샌드박스. 루트로 도는 컨테이너·CI에서는 끈다
    pub sandbox: bool,
    /// CEF 파일(리소스·로케일) 폴더. `None`이면 실행 파일 옆
    pub cef_dir: Option<PathBuf>,
    /// 추가 명령줄 스위치 (`--` 없이 "이름" 또는 "이름=값")
    pub extra_switches: Vec<String>,
    /// 다운로드를 묻지 않고 저장할 폴더
    pub download_dir: PathBuf,
    /// 화면을 CEF 안의 타이머(최대 60fps)가 아니라 앱이 `begin_frame`으로 부른다 (모니터 주사율에 맞춤, 설계 9)
    pub external_begin_frame: bool,
}

/// OS의 다운로드 폴더. Linux는 `user-dirs.dirs`의 `XDG_DOWNLOAD_DIR`(한국어 데스크톱은 "다운로드")를 따른다
pub fn default_download_dir() -> PathBuf {
    let home =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    #[cfg(target_os = "linux")]
    {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
        if let Some(dir) =
            std::fs::read_to_string(config.join("user-dirs.dirs")).ok().and_then(|t| xdg_download_dir(&t, &home))
        {
            return dir;
        }
    }
    home.join("Downloads")
}

/// `user-dirs.dirs`의 `XDG_DOWNLOAD_DIR="$HOME/다운로드"` 줄을 읽는다 (Linux)
#[cfg(any(target_os = "linux", test))]
pub(crate) fn xdg_download_dir(text: &str, home: &Path) -> Option<PathBuf> {
    let line = text.lines().map(str::trim).find(|l| l.starts_with("XDG_DOWNLOAD_DIR="))?;
    let v = line.split_once('=')?.1.trim().trim_matches('"');
    let p = match v.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(v),
    };
    (p.is_absolute() && p != home).then_some(p)
}

/// 메모리를 아끼려고 끄는 크롬 내장 기능 (설계 2-4). Widevine이 컴포넌트로 오므로 component-update는 끄지 않는다
pub const DEFAULT_SWITCHES: &[&str] = &[
    "disable-features=OptimizationHints,Translate,MediaRouter,SpareRendererForSitePerProcess,Prerender2,SpeculationRulesPrefetchFuture",
    "disable-background-networking",
];

/// 창 없는 렌더링의 화면 속도 기본값. macOS는 120: 60이면 가상 GPU에서 엔진이 화면을 초당 약 10장만 냈고,
/// 120이면 2배 넘게 냈다 (계획 3 Task 8, CI 측정). 화면 박자는 앱이 모니터 주사율로 따로 넣으므로 이 값은 상한이다
pub fn default_frame_rate(macos: bool) -> u32 {
    if macos { 120 } else { 60 }
}

impl CefConfig {
    pub fn new(cache_dir: PathBuf) -> CefConfig {
        CefConfig {
            cache_dir,
            frame_rate: default_frame_rate(cfg!(target_os = "macos")),
            gpu: true,
            sandbox: true,
            cef_dir: None,
            extra_switches: DEFAULT_SWITCHES.iter().map(|s| s.to_string()).collect(),
            download_dir: default_download_dir(),
            external_begin_frame: true,
        }
    }

    /// 진단용 설정 (측정 실험): 엔진 스위치 몇 개(공백으로 구분)와 창 없는 화면 속도.
    /// `disable-features=`는 기본 목록에 합친다 (같은 스위치를 두 번 넣으면 앞의 것이 사라진다)
    pub fn apply_diagnostics(&mut self, extra: Option<&str>, frame_rate: Option<&str>) {
        const FEATURES: &str = "disable-features=";
        for sw in extra.unwrap_or("").split_whitespace() {
            let merged = sw.strip_prefix(FEATURES).and_then(|more| {
                let have = self.extra_switches.iter_mut().find(|s| s.starts_with(FEATURES))?;
                have.push(',');
                have.push_str(more);
                Some(())
            });
            if merged.is_none() {
                self.extra_switches.push(sw.to_string());
            }
        }
        if let Some(rate) = frame_rate.and_then(|r| r.trim().parse::<u32>().ok()) {
            self.frame_rate = rate.clamp(1, 240);
        }
    }

    /// 환경 변수의 진단 설정: `EVE_EXTRA_SWITCHES`(공백으로 구분), `EVE_FRAME_RATE`
    pub fn apply_diagnostics_from_env(&mut self) {
        let extra = std::env::var("EVE_EXTRA_SWITCHES").ok();
        let rate = std::env::var("EVE_FRAME_RATE").ok();
        self.apply_diagnostics(extra.as_deref(), rate.as_deref());
    }

    /// 시험용: 샌드박스·GPU 끔, CEF 파일은 `CEF_PATH`, 화면 없는 환경에서도 돌게
    pub fn for_tests(cache_dir: PathBuf) -> CefConfig {
        let mut c = CefConfig::new(cache_dir);
        c.gpu = false;
        c.sandbox = false;
        c.frame_rate = 30;
        c.cef_dir = std::env::var_os("CEF_PATH").map(PathBuf::from);
        c.download_dir = c.cache_dir.join("downloads");
        c.extra_switches.extend(["ozone-platform=headless", "disable-gpu", "use-mock-keychain"].map(String::from));
        c
    }
}

/// Linux(glibc): CEF는 크롬과 달리 PartitionAlloc을 malloc으로 쓰지 않고 glibc malloc을 쓴다 (앱 호환 때문에 CEF가 끔).
/// glibc는 스레드마다 메모리 구역(arena)을 만들고, 크게 해제한 뒤에는 돌려주는 기준을 32MB까지 올려서
/// 해제한 메모리가 운영체제로 돌아가지 않는다. 측정(유튜브 등 실제 사이트 10개): 1150MB → 970MB, 크롬 1018MB.
/// 4K60 VP9 끊김·첫 프레임, DOM·캔버스 속도는 그대로였다.
///
/// 모든 프로세스가 `main` 맨 앞에서 `subprocess_dispatch`를 부르고, 렌더러는 그 뒤에 zygote에서 갈라지므로 모두 적용된다.
/// `GLIBC_TUNABLES`에 malloc 설정이 있으면 (실험용) 건드리지 않는다.
fn tune_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        if std::env::var("GLIBC_TUNABLES").is_ok_and(|t| t.contains("glibc.malloc.")) {
            return;
        }
        // SAFETY: mallopt는 설정값만 바꾼다. 다른 스레드가 생기기 전(main 맨 앞)에 부른다
        unsafe {
            libc::mallopt(libc::M_ARENA_MAX, 1);
            libc::mallopt(libc::M_TRIM_THRESHOLD, 128 * 1024);
            libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        }
    }
}

/// 엔진 캐시 폴더를 만들고 실제 경로(심볼릭 링크를 푼 것)를 돌려준다. macOS 임시 폴더는 /private/var의 링크인데
/// 크로미움 하위 프로세스의 샌드박스 규칙은 실제 경로로만 맞춰져, 링크 경로면 GPU·네트워크 프로세스가 바로 끝났다.
/// Windows는 canonicalize가 `\\?\` 경로를 주므로 그대로 쓴다
fn engine_cache_dir(dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    if cfg!(unix) { dir.canonicalize() } else { Ok(dir.to_path_buf()) }
}

/// macOS는 CEF 프레임워크를 직접 불러야 한다 (앱 번들 안의 위치). 도우미 앱(eve Helper*.app)은
/// Contents/Frameworks 안에 있어 프레임워크가 세 단계 위에 있다. 번들 밖에서 실행하면 불러올 수 없다.
///
/// 도우미는 프레임워크를 불러오기 **전에** 샌드박스에 들어간다 (CEF cefsimple의 process_helper_mac.cc와 같은 순서).
/// 이것이 없으면 샌드박스를 켠 채로 모든 도우미(GPU·네트워크·렌더러)가 cef_execute_process 안에서 바로 끝났다
#[cfg(target_os = "macos")]
fn mac_load_framework(args: &Args) -> Result<Option<cef::sandbox::Sandbox>, i32> {
    let exe = std::env::current_exe().map_err(|_| 1)?;
    let helper = exe.to_string_lossy().contains(".app/Contents/Frameworks/");
    let base = exe.parent().ok_or(1)?.join(if helper { "../../.." } else { "../Frameworks" });
    let framework = base.join("Chromium Embedded Framework.framework");
    if !framework.exists() {
        eprintln!("CEF 프레임워크를 찾지 못했습니다 (Eve.app 안에서 실행해야 합니다): {}", base.display());
        return Err(1);
    }
    let mut sandbox = None;
    if helper && mac_helper_sandboxed(std::env::args()) {
        if !framework.join("Libraries/libcef_sandbox.dylib").exists() {
            eprintln!("CEF 샌드박스 라이브러리가 없습니다: {}", framework.display());
            return Err(1);
        }
        let mut s = cef::sandbox::Sandbox::new();
        s.initialize(args.as_main_args());
        sandbox = Some(s);
    }
    let loader = library_loader::LibraryLoader::new(&exe, helper);
    if !loader.load() {
        return Err(1);
    }
    std::mem::forget(loader);
    Ok(sandbox)
}

/// 도우미가 샌드박스에 들어가야 하는가: 브라우저가 샌드박스를 끄면 하위 프로세스에 --no-sandbox를 넘긴다
#[cfg(any(target_os = "macos", test))]
fn mac_helper_sandboxed(mut args: impl Iterator<Item = String>) -> bool {
    !args.any(|a| a == "--no-sandbox")
}

/// CEF 하위 프로세스면 그 일을 하고 종료 코드를 돌려준다. 브라우저(앱) 프로세스면 `None`
pub fn subprocess_dispatch() -> Option<i32> {
    tune_allocator();
    let args = Args::new();
    // macOS 도우미의 샌드박스: 프로세스가 끝날 때까지 쥐고 있어야 한다
    #[cfg(target_os = "macos")]
    let _sandbox = match mac_load_framework(&args) {
        Ok(sandbox) => sandbox,
        Err(code) => return Some(code),
    };
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let cmd = args.as_cmd_line()?;
    let is_browser = cmd.has_switch(Some(&CefString::from("type"))) != 1;
    if is_browser {
        return None;
    }
    let mut app = client::app(Arc::new(Mutex::new(None)), vec![]);
    let code = execute_process(Some(args.as_main_args()), Some(&mut app), std::ptr::null_mut());
    Some(code.max(0))
}

struct Page {
    browser: cef::Browser,
    _devtools: Option<Registration>,
}

/// 크롬 엔진
pub struct CefEngine {
    shared: Arc<Mutex<Shared>>,
    filter: Arc<RwLock<Option<RequestFilter>>>,
    pages: HashMap<PageId, Page>,
    /// 앱이 닫았지만 받는 중인 다운로드가 있어 숨겨 둔 페이지 (CEF는 페이지를 닫으면 그 다운로드 소식을 더 주지 않는다).
    /// 다운로드가 모두 끝나면 정말 닫는다. 한 번 들어간 번호는 지우지 않는다 (늦게 온 이벤트를 거르려고)
    parked: HashSet<PageId>,
    next_ticket: u64,
    cfg: CefConfig,
    /// 페이지마다 누르고 있는 마우스 단추 (이동 이벤트에 실어 보낸다)
    held: HashMap<PageId, u32>,
}

impl CefEngine {
    /// CEF를 시작한다. 한 프로세스에서 한 번만 (CEF 제약)
    pub fn start(cfg: CefConfig, waker: Waker) -> Result<CefEngine, EngineError> {
        let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
        let cache_dir = engine_cache_dir(&cfg.cache_dir).map_err(|e| EngineError::RenderingContext(e.to_string()))?;
        let waker = Arc::new(Mutex::new(Some(waker)));
        let mut app = client::app(waker, cfg.extra_switches.clone());
        let mut settings = Settings {
            windowless_rendering_enabled: 1,
            external_message_pump: 1,
            multi_threaded_message_loop: 0,
            no_sandbox: (!cfg.sandbox) as _,
            background_color: 0,
            cache_path: CefString::from(cache_dir.to_string_lossy().as_ref()),
            root_cache_path: CefString::from(cache_dir.to_string_lossy().as_ref()),
            log_severity: LogSeverity::WARNING,
            ..Default::default()
        };
        // macOS는 리소스·로케일이 프레임워크 번들 안에 있어 CEF가 스스로 찾는다. 다른 폴더를 주면 하위 프로세스가
        // 리소스를 못 찾고 끝난다 (GPU process isn't usable)
        if let Some(dir) = cfg.cef_dir.as_ref().filter(|_| !cfg!(target_os = "macos")) {
            settings.resources_dir_path = CefString::from(dir.to_string_lossy().as_ref());
            settings.locales_dir_path = CefString::from(dir.join("locales").to_string_lossy().as_ref());
        }
        // macOS: CEF는 시작 전에 CefAppProtocol을 구현한 NSApp이 있어야 한다 (창 없는 도구는 아무도 만들지 않는다)
        #[cfg(target_os = "macos")]
        mac_app::ensure_app();
        let args = Args::new();
        if initialize(Some(args.as_main_args()), Some(&settings), Some(&mut app), std::ptr::null_mut()) != 1 {
            return Err(EngineError::RenderingContext("CEF를 시작하지 못했습니다".into()));
        }
        let shared = Shared {
            cfg_gpu: cfg.gpu,
            frame_rate: cfg.frame_rate,
            external_begin_frame: cfg.external_begin_frame,
            download_dir: crate::native_path(&cfg.download_dir),
            ..Default::default()
        };
        Ok(CefEngine {
            shared: Arc::new(Mutex::new(shared)),
            filter: Arc::new(RwLock::new(None)),
            pages: HashMap::new(),
            parked: HashSet::new(),
            next_ticket: 0,
            held: HashMap::new(),
            cfg,
        })
    }

    /// 모든 페이지를 닫고 CEF를 끈다
    pub fn shutdown(mut self) {
        let ids: Vec<PageId> = self.pages.keys().copied().collect();
        for id in ids {
            self.close_page(id);
        }
        let start = std::time::Instant::now();
        while !self.shared.lock().unwrap().live.is_empty() && start.elapsed() < Duration::from_secs(10) {
            do_message_loop_work();
            // 끄는 동안 만들어진 팝업도 닫는다
            self.adopt_popups();
            let ids: Vec<PageId> = self.pages.keys().copied().collect();
            for id in ids {
                self.close_page(id);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        cef::shutdown();
    }

    /// GPU 공유 텍스처로 화면을 받을 wgpu 장치. 앱의 화면 그리기와 같은 장치여야 한다
    pub fn set_gpu(&mut self, device: wgpu::Device, queue: wgpu::Queue) {
        self.shared.lock().unwrap().gpu = Some((device, queue));
    }

    /// 열려 있는 페이지들
    pub fn pages(&self) -> Vec<PageId> {
        let mut v: Vec<PageId> = self.pages.keys().copied().collect();
        v.sort();
        v
    }

    /// DevTools 명령 (결과는 받지 않는다). 번호는 스크립트 티켓과 겹치지 않게 같은 수열에서
    fn devtools(&mut self, id: PageId, method: &str, params: serde_json::Value) {
        self.next_ticket += 1;
        let msg = serde_json::json!({ "id": self.next_ticket, "method": method, "params": params }).to_string();
        if let Some(h) = self.host(id) {
            h.send_dev_tools_message(Some(msg.as_bytes()));
        }
    }

    /// 페이지의 화면 통계
    pub fn frame_stats(&self, id: PageId) -> FrameStats {
        self.shared.lock().unwrap().stats.get(&id).copied().unwrap_or_default()
    }

    /// CEF가 만든 팝업 브라우저를 페이지로 등록한다 (스크립트 실행용 DevTools 연결 포함)
    fn adopt_popups(&mut self) {
        let adopted = std::mem::take(&mut self.shared.lock().unwrap().adopted);
        for (id, browser) in adopted {
            self.register(id, browser);
        }
    }

    fn register(&mut self, id: PageId, browser: cef::Browser) {
        let mut observer = eval::observer(id, self.shared.clone());
        let reg = browser.host().and_then(|h| h.add_dev_tools_message_observer(Some(&mut observer)));
        self.pages.insert(id, Page { browser, _devtools: reg });
    }

    fn host(&self, id: PageId) -> Option<BrowserHost> {
        self.pages.get(&id).and_then(|p| p.browser.host())
    }
}

/// 숨겨 둔 페이지 중 받는 중인 다운로드가 없어 이제 닫을 것 (아직 열려 있는 것만 의미가 있다)
fn parked_ready_to_close(parked: &HashSet<PageId>, download_pages: &HashMap<u32, PageId>) -> Vec<PageId> {
    let mut v: Vec<PageId> = parked.iter().copied().filter(|p| !download_pages.values().any(|d| d == p)).collect();
    v.sort_by_key(|p| p.0);
    v
}

/// 앱에 넘길 이벤트인가: 앱이 닫은(숨겨 둔) 페이지는 다운로드 소식만 넘긴다
fn keep_event(parked: &HashSet<PageId>, page: PageId, ev: &PageEvent) -> bool {
    !parked.contains(&page) || matches!(ev, PageEvent::Download { .. })
}

impl Engine for CefEngine {
    fn create_page(&mut self, url: &str, size: (u32, u32), scale: f32) -> PageId {
        let (id, gpu) = {
            let mut s = self.shared.lock().unwrap();
            let id = s.alloc_page();
            s.sizes.insert(id, (clamp_size(size.0, size.1), scale));
            s.live.insert(id);
            (id, s.gpu_ready())
        };
        let window_info = WindowInfo {
            windowless_rendering_enabled: 1,
            shared_texture_enabled: gpu as _,
            external_begin_frame_enabled: self.cfg.external_begin_frame as _,
            ..Default::default()
        };
        let browser_settings = BrowserSettings {
            windowless_frame_rate: self.cfg.frame_rate as _,
            background_color: 0xFFFF_FFFF,
            ..Default::default()
        };
        let mut client = client::client(id, self.shared.clone(), self.filter.clone());
        let browser = browser_host_create_browser_sync(
            Some(&window_info),
            Some(&mut client),
            Some(&CefString::from(url)),
            Some(&browser_settings),
            None,
            None,
        );
        if let Some(browser) = browser {
            self.register(id, browser);
        } else {
            let mut s = self.shared.lock().unwrap();
            s.live.remove(&id);
            s.events.push((id, PageEvent::Crashed));
        }
        id
    }

    fn close_page(&mut self, id: PageId) {
        self.held.remove(&id);
        self.shared.lock().unwrap().drags.remove(&id);
        let downloading = self.shared.lock().unwrap().download_pages.values().any(|p| *p == id);
        if downloading && self.pages.contains_key(&id) {
            // 숨기고 소리를 끈 채 남긴다. 다운로드는 탐색과 상관없이 계속되므로 빈 페이지로 바꿔 메모리를 돌려준다
            if let Some(h) = self.host(id) {
                h.was_hidden(1);
                h.set_audio_muted(1);
            }
            self.load(id, "about:blank");
            self.parked.insert(id);
            return;
        }
        if let Some(p) = self.pages.remove(&id)
            && let Some(h) = p.browser.host()
        {
            h.close_browser(1);
        }
    }

    fn load(&mut self, id: PageId, url: &str) {
        if let Some(f) = self.pages.get(&id).and_then(|p| p.browser.main_frame()) {
            f.load_url(Some(&CefString::from(url)));
        }
    }

    fn back(&mut self, id: PageId) {
        if let Some(p) = self.pages.get(&id) {
            p.browser.go_back();
        }
    }

    fn forward(&mut self, id: PageId) {
        if let Some(p) = self.pages.get(&id) {
            p.browser.go_forward();
        }
    }

    fn reload(&mut self, id: PageId) {
        if let Some(p) = self.pages.get(&id) {
            p.browser.reload();
        }
    }

    fn stop(&mut self, id: PageId) {
        if let Some(p) = self.pages.get(&id) {
            p.browser.stop_load();
        }
    }

    fn resize(&mut self, id: PageId, size: (u32, u32), scale: f32) {
        self.shared.lock().unwrap().sizes.insert(id, (clamp_size(size.0, size.1), scale));
        if let Some(h) = self.host(id) {
            h.notify_screen_info_changed();
            h.was_resized();
        }
    }

    fn set_visible(&mut self, id: PageId, visible: bool) {
        if let Some(h) = self.host(id) {
            h.was_hidden((!visible) as _);
        }
    }

    fn set_muted(&mut self, id: PageId, muted: bool) {
        if let Some(h) = self.host(id) {
            h.set_audio_muted(muted as _);
        }
    }

    fn send_input(&mut self, id: PageId, ev: InputEvent) {
        let Some(h) = self.host(id) else { return };
        let held = self.held.entry(id).or_default();
        input::track(held, &ev);
        let held = *held;
        if let Some(ev) = dnd::input(&self.shared, id, &h, ev, held) {
            input::send(&h, ev, held);
        }
    }

    fn cancel_drag(&mut self, id: PageId) {
        if let Some(h) = self.host(id) {
            dnd::cancel(&self.shared, id, &h);
        }
    }

    fn edit(&mut self, id: PageId, cmd: EditCommand) {
        let Some(b) = self.pages.get(&id).map(|p| p.browser.clone()) else { return };
        let Some(f) = b.focused_frame().or_else(|| b.main_frame()) else { return };
        match cmd {
            EditCommand::Undo => f.undo(),
            EditCommand::Redo => f.redo(),
            EditCommand::Cut => f.cut(),
            EditCommand::Copy => f.copy(),
            EditCommand::Paste => f.paste(),
            EditCommand::SelectAll => f.select_all(),
        }
    }

    fn eval(&mut self, id: PageId, js: &str) -> EvalTicket {
        self.next_ticket += 1;
        let t = EvalTicket(self.next_ticket);
        match self.host(id) {
            Some(h) => {
                self.shared.lock().unwrap().pending.insert(t.0 as i32, t);
                if h.send_dev_tools_message(Some(eval::request(t, js).as_bytes())) != 1 {
                    let mut s = self.shared.lock().unwrap();
                    s.pending.remove(&(t.0 as i32));
                    s.evals.push((t, Err("스크립트를 보내지 못했습니다".into())));
                }
            }
            None => self.shared.lock().unwrap().evals.push((t, Err("없는 페이지입니다".into()))),
        }
        t
    }

    fn set_request_filter(&mut self, f: RequestFilter) {
        *self.filter.write().unwrap() = Some(f);
    }

    fn set_dark(&mut self, id: PageId, dark: bool) {
        let value = if dark { "dark" } else { "light" };
        self.devtools(
            id,
            "Emulation.setEmulatedMedia",
            serde_json::json!({ "media": "", "features": [{ "name": "prefers-color-scheme", "value": value }] }),
        );
        // 크롬의 "웹 콘텐츠 자동 다크 모드": 다크 테마가 없는 페이지를 엔진이 어둡게 그린다 (사진·그림은 뒤집지 않고,
        // 스스로 다크 테마가 있는 페이지는 그대로 둔다)
        self.devtools(id, "Emulation.setAutoDarkModeOverride", serde_json::json!({ "enabled": dark }));
    }

    fn begin_frame(&mut self, id: PageId) {
        if self.cfg.external_begin_frame
            && let Some(h) = self.host(id)
        {
            h.send_external_begin_frame();
        }
    }

    fn invalidate(&mut self, id: PageId) {
        if let Some(h) = self.host(id) {
            h.invalidate(PaintElementType::VIEW);
        }
    }

    fn exit_fullscreen(&mut self, id: PageId) {
        if let Some(h) = self.host(id) {
            h.exit_fullscreen(1);
        }
    }

    fn download_action(&mut self, id: u32, action: DownloadAction) {
        let cb = self.shared.lock().unwrap().download_callbacks.get(&id).cloned();
        if let Some(cb) = cb {
            match action {
                DownloadAction::Pause => cb.pause(),
                DownloadAction::Resume => cb.resume(),
                DownloadAction::Cancel => cb.cancel(),
            }
        }
    }

    fn start_download(&mut self, page: PageId, url: &str) {
        if let Some(h) = self.host(page) {
            h.start_download(Some(&CefString::from(url)));
        }
    }

    fn pump(&mut self) {
        do_message_loop_work();
        self.adopt_popups();
        let ready = parked_ready_to_close(&self.parked, &self.shared.lock().unwrap().download_pages);
        for id in ready {
            if let Some(p) = self.pages.remove(&id)
                && let Some(h) = p.browser.host()
            {
                h.close_browser(1);
            }
        }
    }

    fn drain_events(&mut self) -> Vec<(PageId, PageEvent)> {
        let mut events = std::mem::take(&mut self.shared.lock().unwrap().events);
        events.retain(|(p, ev)| keep_event(&self.parked, *p, ev));
        events
    }

    fn drain_evals(&mut self) -> Vec<(EvalTicket, Result<serde_json::Value, String>)> {
        std::mem::take(&mut self.shared.lock().unwrap().evals)
    }

    fn take_frame(&mut self, id: PageId) -> Option<crate::api::Frame> {
        self.shared.lock().unwrap().frames.remove(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parked_pages_close_after_their_downloads_and_only_report_downloads() {
        let (a, b) = (PageId(1), PageId(2));
        let parked: HashSet<PageId> = [a, b].into();
        let live: HashMap<u32, PageId> = [(9, a)].into();
        // a는 받는 중이라 남고, b는 받을 것이 없어 닫는다
        assert_eq!(parked_ready_to_close(&parked, &live), vec![b]);
        let dl = PageEvent::Download {
            id: 9,
            name: "x".into(),
            url: "u".into(),
            received: 0,
            total: None,
            speed: 0,
            state: DownloadState::InProgress,
        };
        assert!(keep_event(&parked, a, &dl));
        assert!(!keep_event(&parked, a, &PageEvent::Closed));
        assert!(!keep_event(&parked, a, &PageEvent::TitleChanged("about:blank".into())));
        assert!(keep_event(&parked, PageId(3), &PageEvent::Closed));
    }

    #[test]
    fn macos_defaults_include_the_faster_compositor() {
        // macOS 가상 GPU에서 60이면 엔진이 화면을 초당 약 10장만 냈다. 120이면 2배 넘게 (계획 3 Task 8 측정)
        assert_eq!(default_frame_rate(true), 120);
        assert_eq!(default_frame_rate(false), 60);
        assert_eq!(CefConfig::new("/c".into()).frame_rate, default_frame_rate(cfg!(target_os = "macos")));
    }

    #[test]
    fn diagnostic_overrides_merge_features_and_set_frame_rate() {
        let mut c = CefConfig::new("/c".into());
        c.apply_diagnostics(Some("disable-features=SkiaGraphite  use-angle=metal"), Some("120"));
        assert_eq!(c.frame_rate, 120);
        let df: Vec<&String> = c.extra_switches.iter().filter(|s| s.starts_with("disable-features=")).collect();
        assert_eq!(df.len(), 1, "같은 스위치를 두 번 넣으면 앞의 것이 사라진다: {df:?}");
        assert!(df[0].contains("Translate") && df[0].ends_with(",SkiaGraphite"), "{}", df[0]);
        assert!(c.extra_switches.iter().any(|s| s == "use-angle=metal"));
        c.apply_diagnostics(None, Some("abc"));
        assert_eq!(c.frame_rate, 120, "잘못된 값은 무시");
        c.apply_diagnostics(None, Some("1000"));
        assert_eq!(c.frame_rate, 240, "엔진이 받는 범위 안으로");
    }

    #[test]
    fn xdg_download_dir_follows_user_dirs_file() {
        let home = Path::new("/srv/me");
        let t = "# 주석\nXDG_DESKTOP_DIR=\"$HOME/바탕화면\"\nXDG_DOWNLOAD_DIR=\"$HOME/다운로드\"\n";
        assert_eq!(xdg_download_dir(t, home), Some(PathBuf::from("/srv/me/다운로드")));
        assert_eq!(xdg_download_dir("XDG_DOWNLOAD_DIR=\"/data/dl\"", home), Some(PathBuf::from("/data/dl")));
        // 집 폴더 자체나 상대 경로는 쓰지 않는다 (기본값 ~/Downloads로)
        assert_eq!(xdg_download_dir("XDG_DOWNLOAD_DIR=\"$HOME/\"", home), None);
        assert_eq!(xdg_download_dir("XDG_DOWNLOAD_DIR=\"dl\"", home), None);
        assert_eq!(xdg_download_dir("", home), None);
    }

    #[test]
    fn helpers_enter_the_sandbox_unless_the_browser_turned_it_off() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter();
        assert!(mac_helper_sandboxed(args(&["eve Helper (GPU)", "--type=gpu-process"])));
        assert!(!mac_helper_sandboxed(args(&["eve Helper (GPU)", "--type=gpu-process", "--no-sandbox"])));
    }

    /// macOS 임시 폴더(/var/folders/..)는 /private/var의 심볼릭 링크다. 크로미움 하위 프로세스의 샌드박스 규칙은
    /// 실제 경로로만 맞춰져, 링크 경로를 캐시로 주면 GPU·네트워크 프로세스가 시작하자마자 끝났다
    #[cfg(unix)]
    #[test]
    fn cache_dir_is_created_and_given_by_its_real_path() {
        let base = std::env::temp_dir().join(format!("eve-cache-link-{}", std::process::id()));
        let real = base.join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = base.join("link");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let dir = engine_cache_dir(&link.join("engine")).unwrap();
        assert_eq!(dir, real.canonicalize().unwrap().join("engine"));
        assert!(dir.is_dir());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
