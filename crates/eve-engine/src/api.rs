//! 엔진 중립 API (`docs/superpowers/specs/2026-12-01-eve-next-design.md`).
//!
//! 앱은 이 타입들로만 엔진과 이야기한다. 크롬 엔진(`cef_backend`)과 시험용 엔진(`fake`)이 이것을 구현한다.

use std::path::{Path, PathBuf};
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
    /// 사이트 아이콘 (RGBA 8비트, 알파는 곱하지 않은 값). 탭에 그린다
    Favicon {
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    },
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
    /// 주 프레임이 새 문서를 시작했다 (페이지에 넣을 스크립트를 이때 넣는다)
    LoadStarted,
    /// 주 프레임을 다 불러왔다 (HTTP 상태, 파일·data 주소는 0일 수 있다)
    LoadFinished {
        status: i32,
    },
    /// 마우스를 올린 링크 주소 (없으면 `None`)
    StatusText(Option<String>),
    /// 이 페이지가 새 페이지를 열었다 (`target=_blank`, 사용자 동작으로 연 `window.open`).
    /// 엔진이 이미 만들었고(숨김, 여는 페이지와 같은 크기) `window.opener`가 이어져 있다.
    /// 앱은 탭으로 받거나 `close_page`로 닫는다
    NewPage {
        page: PageId,
        url: String,
        kind: OpenKind,
    },
    /// 사용자 동작 없이 연 팝업을 막았다. 크롬의 팝업 차단기가 먼저 막은 것은 여기 오지 않는다
    /// (그때 페이지의 `window.open`은 `null`을 돌려받는다). 차단 알림 UI는 설계 3의 단계에서 정한다
    PopupBlocked {
        url: String,
    },
    /// 다운로드 진행 (묻지 않고 다운로드 폴더에 저장한다). `url`은 다시 받기용, `speed`는 초당 바이트
    Download {
        id: u32,
        name: String,
        url: String,
        received: u64,
        total: Option<u64>,
        speed: u64,
        state: DownloadState,
    },
    AudioPlaying(bool),
    Fullscreen(bool),
    /// 페이지 안에서 끌기가 시작됐다 (고른 글, 링크 주소). 끄는 동안 마우스 이동·떼기는 엔진이 끌기로 쓴다
    DragStarted {
        text: String,
        link: Option<String>,
    },
    /// 끄는 곳에 받는 곳(입력칸·웹 앱의 놓는 자리)이 생기거나 없어졌다
    DragAccept(bool),
    /// 끌기가 끝났다. `accepted`면 페이지가 받았다. `moved`는 시작점에서 놓은 곳까지 CSS 픽셀,
    /// `canceled`는 Esc나 `Engine::cancel_drag`로 끝냈다
    DragEnded {
        text: String,
        link: Option<String>,
        accepted: bool,
        moved: f32,
        canceled: bool,
    },
    /// 한글 등 조합 중인 글자의 자리 (페이지 왼쪽 위 기준 CSS 픽셀 x, y, 너비, 높이).
    /// OS의 입력기 후보 창을 이 아래에 띄운다
    ImeArea(f32, f32, f32, f32),
    /// 페이지를 오른쪽 클릭했다 (엔진의 메뉴는 띄우지 않는다. 앱이 그린다)
    ContextMenu(MenuInfo),
    Crashed,
    Closed,
    /// 새 화면이 준비됐다 (`Engine::take_frame`으로 가져간다)
    FrameReady,
}

/// 오른쪽 클릭한 곳에 있던 것 ([`PageEvent::ContextMenu`])
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuInfo {
    /// 누른 곳 (페이지 왼쪽 위 기준 CSS 픽셀)
    pub x: f32,
    pub y: f32,
    /// 링크 위였다면 그 주소
    pub link: Option<String>,
    /// 고른 글
    pub selection: String,
    /// 입력칸 위였다
    pub editable: bool,
    pub media: MenuMedia,
    /// 그림·영상·소리의 주소
    pub src: Option<String>,
    /// 지금 할 수 있는 편집
    pub can: EditCan,
}

/// 오른쪽 클릭한 곳의 미디어
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuMedia {
    #[default]
    None,
    Image,
    Video,
    Audio,
}

/// 입력칸에서 할 수 있는 편집
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditCan {
    pub undo: bool,
    pub redo: bool,
    pub cut: bool,
    pub copy: bool,
    pub paste: bool,
    pub select_all: bool,
}

/// 페이지의 편집 명령 ([`Engine::edit`])
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// 새 페이지를 어떻게 열려고 했는지 (크롬의 링크 열기 방식)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenKind {
    /// 보통 링크 (`target=_blank`)
    ForegroundTab,
    /// Ctrl+클릭·가운데 클릭
    BackgroundTab,
    /// Shift+클릭 (Eve는 미리보기 Peek로 연다)
    Window,
    /// 크기를 정한 `window.open` (로그인 창 등). Eve는 미리보기 카드로 연다
    Popup,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadState {
    InProgress,
    Paused,
    Done(PathBuf),
    /// 사용자가 취소했다
    Canceled,
    /// 네트워크·디스크 오류로 끊겼다
    Failed,
}

/// 받는 중인 다운로드에 할 일 (`Engine::download_action`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadAction {
    Pause,
    Resume,
    Cancel,
}

/// 페이지 화면 한 장
#[derive(Debug)]
pub enum Frame {
    /// GPU 공유 텍스처에서 복사한 wgpu 텍스처 (CPU를 거치지 않는다)
    #[cfg(feature = "cef")]
    Gpu(wgpu::Texture),
    /// GPU를 쓸 수 없을 때: 엔진이 준 BGRA 8비트 그대로, 한 줄에 `width * 4` 바이트.
    /// 바꾸지 않고 `Bgra8Unorm` 텍스처에 바로 올린다. 사람이 볼 그림으로 읽을 때만 [`bgra_to_rgba`]
    Cpu { bgra: Vec<u8>, width: u32, height: u32 },
}

/// BGRA → RGBA (스크린샷·썸네일처럼 CPU에서 읽을 때)
pub fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bgra.len());
    for px in bgra.chunks_exact(4) {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    /// 페이지(주 프레임) 문서: 새 페이지로 이동
    Document,
    /// iframe 문서
    Frame,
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
    /// 요청을 보낸 페이지
    pub page: PageId,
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
    /// 페이지의 `prefers-color-scheme` (다크 모드를 지원하는 사이트는 스스로 어두워진다)
    fn set_dark(&mut self, id: PageId, dark: bool);
    /// 이 페이지의 다음 화면을 지금 만들게 한다 (외부 화면 박자, `frames::FrameDriver`)
    fn begin_frame(&mut self, id: PageId);
    /// 바뀐 것이 없어도 화면 전체를 다시 그리게 한다 (창을 되돌렸을 때 새 화면 한 장)
    fn invalidate(&mut self, id: PageId);
    /// 페이지의 전체 화면(requestFullscreen)을 끝낸다 (Esc·탭 바꾸기)
    fn exit_fullscreen(&mut self, id: PageId);
    /// 받는 중인 다운로드를 일시정지·계속·취소한다 (끝났거나 모르는 번호면 아무것도 하지 않는다).
    /// 다운로드는 페이지와 따로 산다: 탭을 닫아도 계속 받고 조작할 수 있다
    fn download_action(&mut self, id: u32, action: DownloadAction);
    /// 이 페이지에서 주소를 내려받기 시작한다 (다시 받기). 결과는 `PageEvent::Download`로 온다
    fn start_download(&mut self, page: PageId, url: &str);
    /// 끄는 중인 끌기를 아무 데도 놓지 않고 끝낸다 (마우스를 페이지 밖에서 뗐을 때). 끄는 것이 없으면 아무것도 하지 않는다
    fn cancel_drag(&mut self, id: PageId);
    /// 포커스된 프레임에 편집 명령 (오른쪽 클릭 메뉴의 복사·붙여넣기 등)
    fn edit(&mut self, id: PageId, cmd: EditCommand);
    /// 엔진이 할 일을 처리한다 (엔진이 깨워 달라고 할 때와 매 프레임)
    fn pump(&mut self);
    fn drain_events(&mut self) -> Vec<(PageId, PageEvent)>;
    fn drain_evals(&mut self) -> Vec<(EvalTicket, Result<serde_json::Value, String>)>;
    /// 그 페이지의 가장 최근 화면 (가져가면 비워진다)
    fn take_frame(&mut self, id: PageId) -> Option<Frame>;
}

/// 경로를 OS의 구분자로 다시 쓴다. Windows 크롬 엔진은 `D:\a/b`처럼 `/`가 섞인 곳에 파일을 저장하지 못한다
pub fn native_path(p: &Path) -> PathBuf {
    p.components().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_path_uses_the_os_separator() {
        // Windows 크롬 엔진은 `D:\a/b`처럼 섞인 경로에 저장하지 못한다 (FILE_FAILED, CI에서 확인)
        if cfg!(windows) {
            assert_eq!(native_path(Path::new(r"D:\a/prof\downloads")), PathBuf::from(r"D:\a\prof\downloads"));
        } else {
            assert_eq!(native_path(Path::new("/tmp/a//b/")), PathBuf::from("/tmp/a/b"));
        }
    }
}
