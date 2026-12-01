//! CEF 핸들러들: CEF가 알려 주는 일을 [`PageEvent`]로 바꿔 쌓는다.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use cef::*;

use super::Waker;
use crate::api::{self, *};

/// 핸들러들과 엔진이 함께 쓰는 상태
#[derive(Default)]
pub(crate) struct Shared {
    pub events: Vec<(PageId, PageEvent)>,
    pub evals: Vec<(EvalTicket, Result<serde_json::Value, String>)>,
    /// DevTools 메시지 번호 → 스크립트 요청
    pub pending: HashMap<i32, EvalTicket>,
    pub frames: HashMap<PageId, api::Frame>,
    /// 페이지 크기(CSS 픽셀)와 배율
    pub sizes: HashMap<PageId, ((u32, u32), f32)>,
    /// 아직 닫히지 않은 페이지
    pub live: HashSet<PageId>,
}

fn text(s: Option<&CefString>) -> String {
    s.map(|s| s.to_string()).unwrap_or_default()
}

// --- App: 명령줄 스위치와 메시지 펌프 ---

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

// --- 화면 크기 (화면 받기는 render.rs) ---

wrap_render_handler! {
    struct SizeHandler {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            let Some(rect) = rect else { return };
            let ((w, h), _) = self.shared.lock().unwrap().sizes.get(&self.page).copied().unwrap_or(((800, 600), 1.0));
            rect.x = 0;
            rect.y = 0;
            rect.width = w as _;
            rect.height = h as _;
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, screen_info: Option<&mut ScreenInfo>) -> ::std::os::raw::c_int {
            let Some(info) = screen_info else { return 0 };
            let (_, scale) = self.shared.lock().unwrap().sizes.get(&self.page).copied().unwrap_or(((800, 600), 1.0));
            info.device_scale_factor = scale;
            1
        }
    }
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

        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: ::std::os::raw::c_ulong,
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
    }
}

// --- 팝업·닫힘 ---

wrap_life_span_handler! {
    struct Life {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut cef::Frame>,
            _popup_id: ::std::os::raw::c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            user_gesture: ::std::os::raw::c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            // 엔진은 막고, 앱이 새 탭으로 열지 정한다
            let ev = PageEvent::PopupRequested { url: text(target_url), user_gesture: user_gesture == 1 };
            self.shared.lock().unwrap().events.push((self.page, ev));
            1
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            let mut s = self.shared.lock().unwrap();
            s.live.remove(&self.page);
            s.sizes.remove(&self.page);
            s.frames.remove(&self.page);
            s.events.push((self.page, PageEvent::Closed));
        }
    }
}

// --- 리소스 요청 (광고 차단). 네트워크 스레드에서 불린다 ---

fn resource_kind(t: ResourceType) -> ResourceKind {
    match t {
        ResourceType::MAIN_FRAME | ResourceType::SUB_FRAME => ResourceKind::Document,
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
            Some(Resources::new(self.filter.clone()))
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

// --- 클라이언트: 페이지마다 하나 ---

wrap_client! {
    struct EveClient {
        render: RenderHandler,
        display: DisplayHandler,
        load: LoadHandler,
        life: LifeSpanHandler,
        requests: RequestHandler,
    }

    impl Client {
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
    }
}

pub(crate) fn client(page: PageId, shared: Arc<Mutex<Shared>>, filter: Arc<RwLock<Option<RequestFilter>>>) -> Client {
    EveClient::new(
        SizeHandler::new(page, shared.clone()),
        Display::new(page, shared.clone()),
        Load::new(page, shared.clone()),
        Life::new(page, shared.clone()),
        Requests::new(page, shared, filter),
    )
}
