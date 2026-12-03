//! 화면 없이 페이지를 열고·기다리고·찍고·재기. 측정 도구(probe)와 `eve --screenshot`·`--measure`가 같이 쓴다.
//!
//! 앱과 같은 방식으로 엔진을 돌린다: 엔진이 원할 때 정확히(`PumpClock`), 화면은 주사율에 맞춰 직접 부른다(`FrameDriver`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::cef_backend::{CefConfig, CefEngine};
use crate::frames::FrameDriver;
use crate::pump::{HighResTimer, PumpClock};
use crate::*;

pub const LOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// 엔진의 알림이 없어도 이만큼마다 돌린다 (CEF 권장값). 계획 1에서는 CEF가 다음 화면(BeginFrame)을 다 알리지 않아
/// 4ms가 필요했다 (33ms에서 4K60 VP9 끊김 47~86개). 이제 화면은 앱처럼 `FrameDriver`가 주사율에 맞춰 직접 부른다
pub const PUMP_MAX_IDLE: Duration = Duration::from_millis(33);
/// 측정 화면 주사율 (CI 가상 머신의 화면과 같게)
pub const REFRESH_HZ: f64 = 60.0;

/// 화면 없는 도구용 설정: 앱과 같은 GPU 공유 텍스처 (`EVE_PROBE_CPU`면 CPU 그림), 루트·`EVE_NO_SANDBOX`면 샌드박스 끔, 화면이 없으면 headless.
/// 환경 변수: `CEF_PATH`(CEF 파일), `EVE_AUTOPLAY`(영상 자동 재생), `EVE_EXTRA_SWITCHES`, `EVE_NO_DEFAULT_SWITCHES`
pub fn config() -> CefConfig {
    let cache = std::env::temp_dir().join(format!("eve-probe-{}", std::process::id()));
    let mut c = CefConfig::new(cache);
    c.gpu = wants_gpu(std::env::var("EVE_PROBE_CPU").ok());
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
    // macOS: 키체인 허락 창을 기다리지 않게 (크롬 측정과 같은 스위치)
    #[cfg(target_os = "macos")]
    c.extra_switches.push("use-mock-keychain".into());
    // 시험 영상은 자동 재생해야 한다. 메모리 측정은 사용자와 같은 기본 정책으로 (EVE_AUTOPLAY=1일 때만 허용)
    if std::env::var_os("EVE_AUTOPLAY").is_some() {
        c.extra_switches.push("autoplay-policy=no-user-gesture-required".into());
    }
    // 실험용: EVE_EXTRA_SWITCHES="a b=c" (공백으로 구분)
    if let Ok(extra) = std::env::var("EVE_EXTRA_SWITCHES") {
        c.extra_switches.extend(extra.split_whitespace().map(String::from));
    }
    if std::env::var_os("EVE_NO_DEFAULT_SWITCHES").is_some() {
        c.extra_switches.retain(|s| !crate::cef_backend::DEFAULT_SWITCHES.contains(&s.as_str()));
    }
    c
}

/// 측정은 앱과 같은 화면 경로로 한다 (GPU 공유 텍스처). `EVE_PROBE_CPU`가 있으면 CPU로 화면을 읽는다
fn wants_gpu(probe_cpu: Option<String>) -> bool {
    probe_cpu.is_none()
}

/// 앱처럼 wgpu 장치를 만든다 (CEF 화면을 GPU 텍스처로 받는다). 어댑터가 없으면 `None` (CPU 그림)
fn gpu_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

pub struct Headless {
    pub e: CefEngine,
    /// GPU 공유 텍스처를 받는 장치 (화면 읽기에도 쓴다)
    gpu: Option<(wgpu::Device, wgpu::Queue)>,
    /// 엔진이 원할 때 정확히 돌린다 (앱과 같은 방식: 일정 간격 폴링은 화면 갱신을 흔든다)
    clock: PumpClock,
    /// 보이는 페이지의 다음 화면을 부를 때 (앱과 같은 외부 화면 박자)
    frames: FrameDriver,
    visible: Vec<PageId>,
    /// Windows 타이머 1ms (기본 15.6ms면 펌프가 한 틱씩 늦는다)
    _timer: HighResTimer,
    pub events: Vec<(PageId, PageEvent)>,
    cache: PathBuf,
    /// 진단: 부른 화면 수와 엔진 처리(펌프)에 쓴 시간, 시작 시각
    begin_frames: u64,
    pump_time: Duration,
    /// 화면을 부르는 호출(begin_frame)에 쓴 시간, 기다린 시간, 깨기로 한 시각보다 가장 늦게 깬 정도
    frame_time: Duration,
    wait_time: Duration,
    late_max: Duration,
    started: Instant,
}

/// 진단: 반복 루프가 화면을 몇 번 불렀고 엔진 처리에 얼마를 썼는지
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoopStats {
    pub begin_frames: u64,
    pub pump_ms: u64,
    pub frame_ms: u64,
    pub wait_ms: u64,
    pub late_max_ms: u64,
    pub elapsed_ms: u64,
}

impl Headless {
    /// CEF를 시작한다 (한 프로세스에 한 번)
    pub fn start(cfg: CefConfig) -> Result<Headless, EngineError> {
        let cache = cfg.cache_dir.clone();
        let clock = PumpClock::new(PUMP_MAX_IDLE);
        let c = clock.clone();
        let want_gpu = cfg.gpu;
        let mut e = CefEngine::start(cfg, Box::new(move |d| c.request(d)))?;
        let gpu = if want_gpu { gpu_device() } else { None };
        if let Some((device, queue)) = &gpu {
            e.set_gpu(device.clone(), queue.clone());
        }
        Ok(Headless {
            e,
            gpu,
            clock,
            frames: FrameDriver::new(REFRESH_HZ),
            visible: vec![],
            _timer: HighResTimer::new(),
            events: vec![],
            cache,
            begin_frames: 0,
            pump_time: Duration::ZERO,
            frame_time: Duration::ZERO,
            wait_time: Duration::ZERO,
            late_max: Duration::ZERO,
            started: Instant::now(),
        })
    }

    /// 앱의 이벤트 루프 한 번: 엔진을 돌리고, 때가 되면 보이는 페이지에 화면을 부르고,
    /// 엔진의 요청·다음 화면·`until` 중 가장 이른 때까지 잔다
    pub fn step(&mut self, until: Instant) {
        let t = Instant::now();
        self.e.pump();
        self.pump_time += t.elapsed();
        let new = self.e.drain_events();
        let now = Instant::now();
        if new.iter().any(|(id, _)| self.visible.contains(id)) {
            self.frames.activity(now);
        }
        self.events.extend(new);
        if self.frames.due(now) {
            let t = Instant::now();
            for p in self.visible.clone() {
                self.e.begin_frame(p);
                self.begin_frames += 1;
            }
            self.frame_time += t.elapsed();
        }
        let wake = self.frames.next_at().map_or(until, |t| t.min(until));
        let t = Instant::now();
        let by_engine = self.clock.wait(wake);
        let woke = Instant::now();
        self.wait_time += woke - t;
        if !by_engine {
            self.late_max = self.late_max.max(woke.saturating_duration_since(wake));
        }
    }

    pub fn create(&mut self, url: &str, size: (u32, u32)) -> PageId {
        let p = self.e.create_page(url, size, 1.0);
        self.visible.push(p);
        self.frames.activity(Instant::now());
        p
    }

    pub fn hide(&mut self, p: PageId) {
        self.e.set_visible(p, false);
        self.visible.retain(|v| *v != p);
    }

    pub fn pump_for(&mut self, d: Duration) {
        let end = Instant::now() + d;
        while Instant::now() < end {
            self.step(end);
        }
    }

    pub fn pump_until_title(&mut self, title: &str, max: Duration) {
        let end = Instant::now() + max;
        while Instant::now() < end {
            if self.events.iter().any(|(_, ev)| matches!(ev, PageEvent::TitleChanged(t) if t == title)) {
                return;
            }
            self.step(end);
        }
    }

    /// 페이지를 열고 다 불러올 때까지 기다린다
    pub fn open(&mut self, url: &str, size: (u32, u32)) -> Result<PageId, String> {
        let p = self.create(url, size);
        let start = Instant::now();
        loop {
            if self.events.iter().any(|(id, ev)| *id == p && matches!(ev, PageEvent::LoadState { loading: false, .. }))
            {
                return Ok(p);
            }
            if start.elapsed() > LOAD_TIMEOUT {
                return Err(format!("{}초 안에 열리지 않음: {url}", LOAD_TIMEOUT.as_secs()));
            }
            self.step(Instant::now() + Duration::from_secs(1));
        }
    }

    pub fn eval(&mut self, p: PageId, js: &str) -> Result<serde_json::Value, String> {
        let t = self.e.eval(p, js);
        let start = Instant::now();
        loop {
            if let Some((_, r)) = self.e.drain_evals().into_iter().find(|(k, _)| *k == t) {
                return r;
            }
            if start.elapsed() > Duration::from_secs(30) {
                return Err("스크립트 결과가 오지 않음".into());
            }
            self.step(Instant::now() + Duration::from_secs(1));
        }
    }

    /// 페이지의 화면 한 장 (RGBA). 기다리는 동안 온 마지막 화면, 없으면 다시 그리게 하고 기다린다
    pub fn screenshot(&mut self, p: PageId, size: (u32, u32)) -> Option<(Vec<u8>, u32, u32)> {
        let mut frame = self.e.take_frame(p);
        if frame.is_none() {
            self.e.resize(p, size, 1.0);
            self.pump_for(Duration::from_millis(500));
            frame = self.e.take_frame(p);
        }
        match frame? {
            Frame::Cpu { bgra, width, height } => Some((crate::api::bgra_to_rgba(&bgra), width, height)),
            Frame::Gpu(tex) => {
                let (device, queue) = self.gpu.as_ref()?;
                crate::cef_backend::read_rgba(device, queue, &tex)
            }
        }
    }

    pub fn loop_stats(&self) -> LoopStats {
        LoopStats {
            begin_frames: self.begin_frames,
            pump_ms: self.pump_time.as_millis() as u64,
            frame_ms: self.frame_time.as_millis() as u64,
            wait_ms: self.wait_time.as_millis() as u64,
            late_max_ms: self.late_max.as_millis() as u64,
            elapsed_ms: self.started.elapsed().as_millis() as u64,
        }
    }

    /// 엔진을 끄고 캐시 폴더를 지운다
    pub fn finish(self) {
        let cache = self.cache.clone();
        self.e.shutdown();
        let _ = std::fs::remove_dir_all(cache);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 측정은 앱과 같은 화면 경로(GPU 공유 텍스처)로: CPU로 화면을 읽어 오는 경로는 macOS에서 영상이 60~70% 끊겼다
    #[test]
    fn measuring_uses_the_apps_gpu_path_unless_asked_for_cpu() {
        assert!(wants_gpu(None));
        assert!(!wants_gpu(Some("1".into())));
    }
}
