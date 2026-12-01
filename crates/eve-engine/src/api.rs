//! 엔진 중립 API (`docs/superpowers/specs/2026-12-01-eve-next-design.md`).
//!
//! 앱은 이 타입들로만 엔진과 이야기한다. 크롬 엔진(`cef_backend`)과 시험용 엔진(`fake`)이 이것을 구현한다.

use std::sync::Arc;

/// 엔진 안의 페이지(탭 하나의 웹 화면)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PageId(pub u64);

/// 스크립트 실행 요청 하나. 결과는 `Engine::drain_evals`에서 이 표로 짝을 찾는다
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EvalTicket(pub u64);

/// 수정 키
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    Down,
    Up,
    Char,
}

/// 페이지로 보내는 입력. 좌표는 페이지 안의 CSS 픽셀
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    MouseMove { x: f32, y: f32, mods: Mods },
    MouseLeave,
    MouseButton { x: f32, y: f32, button: MouseButton, down: bool, clicks: u8, mods: Mods },
    Wheel { x: f32, y: f32, dx: f32, dy: f32, mods: Mods },
    Key { kind: KeyKind, windows_key_code: i32, native_key_code: i32, character: Option<char>, mods: Mods },
    ImeSet { text: String, cursor: u32 },
    ImeCommit(String),
    ImeCancel,
    Focus(bool),
}

/// 페이지가 원하는 마우스 커서
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Default,
    Pointer,
    Text,
    Wait,
    Move,
    ResizeEw,
    ResizeNs,
    NotAllowed,
    Grab,
    Grabbing,
    Crosshair,
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// 엔진이 앱에 알리는 일
#[derive(Clone, Debug, PartialEq)]
pub enum PageEvent {
    UrlChanged(String),
    TitleChanged(String),
    LoadState {
        loading: bool,
        can_back: bool,
        can_forward: bool,
    },
    Cursor(CursorKind),
    Console {
        level: ConsoleLevel,
        text: String,
    },
    /// 페이지가 새 창을 열려고 했다. 엔진은 막고, 앱이 새 탭으로 열지 정한다
    PopupRequested {
        url: String,
        user_gesture: bool,
    },
    AudioPlaying(bool),
    Fullscreen(bool),
    Crashed,
    Closed,
    /// 새 화면이 준비됐다 (`Engine::take_frame`으로 가져간다)
    FrameReady,
}

/// 페이지 화면 한 장
#[derive(Debug)]
pub enum Frame {
    /// GPU 공유 텍스처에서 복사한 wgpu 텍스처 (CPU를 거치지 않는다)
    #[cfg(feature = "cef")]
    Gpu(wgpu::Texture),
    /// GPU를 쓸 수 없을 때: RGBA 8비트, 한 줄에 `width * 4` 바이트
    Cpu { rgba: Vec<u8>, width: u32, height: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    Document,
    Script,
    Image,
    Stylesheet,
    Media,
    Xhr,
    Font,
    Other,
}

/// 페이지가 받으려는 리소스 하나 (광고 차단 판단용)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestInfo {
    pub url: String,
    /// 그 리소스를 부른 문서(탭)의 주소
    pub top_url: String,
    pub kind: ResourceKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestVerdict {
    Allow,
    Block,
}

/// 리소스 요청마다 불린다. 엔진의 네트워크 스레드에서 불릴 수 있다
pub type RequestFilter = Arc<dyn Fn(&RequestInfo) -> RequestVerdict + Send + Sync>;

/// 엔진에 넘길 화면 크기. 0은 엔진을 멈추게 할 수 있어 최소 1로 (창 최소화 등)
pub fn clamp_size(width: u32, height: u32) -> (u32, u32) {
    (width.max(1), height.max(1))
}

/// 웹 엔진
pub trait Engine {
    fn create_page(&mut self, url: &str, size: (u32, u32), scale: f32) -> PageId;
    fn close_page(&mut self, id: PageId);
    fn load(&mut self, id: PageId, url: &str);
    fn back(&mut self, id: PageId);
    fn forward(&mut self, id: PageId);
    fn reload(&mut self, id: PageId);
    fn stop(&mut self, id: PageId);
    fn resize(&mut self, id: PageId, size: (u32, u32), scale: f32);
    fn set_visible(&mut self, id: PageId, visible: bool);
    fn set_muted(&mut self, id: PageId, muted: bool);
    fn send_input(&mut self, id: PageId, ev: InputEvent);
    /// 스크립트를 실행한다. 결과는 나중에 `drain_evals`로 (Promise는 끝날 때까지 기다린다)
    fn eval(&mut self, id: PageId, js: &str) -> EvalTicket;
    fn set_request_filter(&mut self, f: RequestFilter);
    /// 엔진이 할 일을 처리한다 (엔진이 깨워 달라고 할 때와 매 프레임)
    fn pump(&mut self);
    fn drain_events(&mut self) -> Vec<(PageId, PageEvent)>;
    fn drain_evals(&mut self) -> Vec<(EvalTicket, Result<serde_json::Value, String>)>;
    /// 그 페이지의 가장 최근 화면 (가져가면 비워진다)
    fn take_frame(&mut self, id: PageId) -> Option<Frame>;
}
