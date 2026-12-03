//! OS 웹뷰: Eve 창 안의 자식 창. 좌표는 창 안의 물리 픽셀.
//!
//! 웹뷰의 소식(제목·주소·다 불러옴·새 창 요청·페이지가 보낸 메시지)은 주 스레드에서 쌓아 두고,
//! 앱이 루프마다 [`OsView::take_events`]로 가져간다.

/// 웹뷰가 알리는 것
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OsEvent {
    Title(String),
    /// 지금 주소 (불러오기 시작·끝)
    Url(String),
    Loaded,
    /// 새 창 요청 (막고 알린다: 앱이 새 탭으로 연다)
    NewWindow(String),
    /// 페이지가 `window.ipc.postMessage`로 보낸 글
    Ipc(String),
}

/// 이 OS에서 OS 엔진 탭을 쓸 수 있는가
pub fn supported() -> bool {
    cfg!(any(windows, target_os = "macos"))
}

/// 사용자에게 보일 엔진 이름
pub fn engine_name() -> &'static str {
    if cfg!(windows) {
        "Edge"
    } else if cfg!(target_os = "macos") {
        "Safari"
    } else {
        ""
    }
}

pub const UNSUPPORTED: &str = "이 OS에서는 OS 엔진 탭을 쓸 수 없습니다";

pub use imp::{OsView, OsWeb};

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use std::borrow::Cow;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    use wry::dpi::{PhysicalPosition, PhysicalSize};
    use wry::raw_window_handle::HasWindowHandle;
    use wry::{NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder};

    use super::OsEvent;
    use crate::layout::Rect;
    use crate::probe::PROBE_HTML;

    type Events = Rc<RefCell<Vec<OsEvent>>>;

    /// 프로필 하나의 OS 엔진 (쿠키·로그인을 `data_dir`에 둔다). 모든 OS 엔진 탭이 함께 쓴다
    pub struct OsWeb {
        ctx: WebContext,
    }

    impl OsWeb {
        pub fn new(data_dir: Option<PathBuf>) -> OsWeb {
            OsWeb { ctx: WebContext::new(data_dir) }
        }

        /// `url`을 여는 웹뷰를 `window` 안 `bounds`에 만든다
        pub fn open<W: HasWindowHandle>(&mut self, window: &W, url: &str, bounds: Rect) -> Result<OsView, String> {
            build(WebViewBuilder::new_with_web_context(&mut self.ctx).with_url(url), window, bounds)
        }

        /// DRM 시험 페이지를 보안 페이지로 연다 (결과는 `OsEvent::Ipc`)
        pub fn probe<W: HasWindowHandle>(&mut self, window: &W, bounds: Rect) -> Result<OsView, String> {
            let b = WebViewBuilder::new_with_web_context(&mut self.ctx)
                .with_custom_protocol("eveprobe".into(), |_, _| {
                    wry::http::Response::builder()
                        .header("Content-Type", "text/html; charset=utf-8")
                        .body(Cow::Borrowed(PROBE_HTML.as_bytes()))
                        .unwrap_or_default()
                })
                .with_url("eveprobe://localhost/");
            // Windows: https://eveprobe.localhost/ (보안 페이지여야 EME를 쓸 수 있다)
            #[cfg(windows)]
            let b = {
                use wry::WebViewBuilderExtWindows;
                b.with_https_scheme(true)
            };
            build(b, window, bounds)
        }
    }

    fn wry_rect(r: Rect) -> wry::Rect {
        wry::Rect {
            position: PhysicalPosition::new(r.x.round() as i32, r.y.round() as i32).into(),
            size: PhysicalSize::new(r.w.round().max(1.0) as u32, r.h.round().max(1.0) as u32).into(),
        }
    }

    fn build<W: HasWindowHandle>(b: WebViewBuilder<'_>, window: &W, bounds: Rect) -> Result<OsView, String> {
        let events: Events = Rc::default();
        let (e1, e2, e3, e4) = (events.clone(), events.clone(), events.clone(), events.clone());
        let view = b
            .with_bounds(wry_rect(bounds))
            .with_autoplay(true)
            .with_document_title_changed_handler(move |t| e1.borrow_mut().push(OsEvent::Title(t)))
            .with_on_page_load_handler(move |p, url| {
                let mut e = e2.borrow_mut();
                e.push(OsEvent::Url(url));
                if matches!(p, PageLoadEvent::Finished) {
                    e.push(OsEvent::Loaded);
                }
            })
            .with_new_window_req_handler(move |url, _| {
                e3.borrow_mut().push(OsEvent::NewWindow(url));
                NewWindowResponse::Deny
            })
            .with_ipc_handler(move |r| e4.borrow_mut().push(OsEvent::Ipc(r.body().clone())))
            .build_as_child(window)
            .map_err(|e| e.to_string())?;
        Ok(OsView { view, events })
    }

    /// 탭 하나의 OS 웹뷰. 버리면 닫힌다
    pub struct OsView {
        view: WebView,
        events: Events,
    }

    impl OsView {
        pub fn load(&self, url: &str) {
            let _ = self.view.load_url(url);
        }

        pub fn reload(&self) {
            let _ = self.view.reload();
        }

        pub fn back(&self) {
            let _ = self.view.evaluate_script("history.back()");
        }

        pub fn forward(&self) {
            let _ = self.view.evaluate_script("history.forward()");
        }

        pub fn set_bounds(&self, r: Rect) {
            let _ = self.view.set_bounds(wry_rect(r));
        }

        pub fn show(&self, on: bool) {
            let _ = self.view.set_visible(on);
        }

        /// 키보드를 Eve 창으로 되돌린다 (웹뷰가 키를 가져가면 Eve 단축키가 듣지 않는다)
        pub fn focus_parent(&self) {
            let _ = self.view.focus_parent();
        }

        pub fn url(&self) -> Option<String> {
            self.view.url().ok()
        }

        pub fn take_events(&self) -> Vec<OsEvent> {
            std::mem::take(&mut *self.events.borrow_mut())
        }
    }
}

/// 지원하지 않는 OS: 만들 수 없다
#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use std::convert::Infallible;
    use std::path::PathBuf;

    use super::{OsEvent, UNSUPPORTED};
    use crate::layout::Rect;

    pub struct OsWeb;

    impl OsWeb {
        pub fn new(_data_dir: Option<PathBuf>) -> OsWeb {
            OsWeb
        }

        pub fn open<W: ?Sized>(&mut self, _window: &W, _url: &str, _bounds: Rect) -> Result<OsView, String> {
            Err(UNSUPPORTED.into())
        }

        pub fn probe<W: ?Sized>(&mut self, _window: &W, _bounds: Rect) -> Result<OsView, String> {
            Err(UNSUPPORTED.into())
        }
    }

    /// 만들어지지 않는 값 (메서드는 부를 수 없다)
    pub struct OsView {
        never: Infallible,
    }

    impl OsView {
        pub fn load(&self, _url: &str) {
            match self.never {}
        }
        pub fn reload(&self) {
            match self.never {}
        }
        pub fn back(&self) {
            match self.never {}
        }
        pub fn forward(&self) {
            match self.never {}
        }
        pub fn set_bounds(&self, _r: Rect) {
            match self.never {}
        }
        pub fn show(&self, _on: bool) {
            match self.never {}
        }
        pub fn focus_parent(&self) {
            match self.never {}
        }
        pub fn url(&self) -> Option<String> {
            match self.never {}
        }
        pub fn take_events(&self) -> Vec<OsEvent> {
            match self.never {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Rect;

    #[test]
    fn linux_says_unsupported() {
        if supported() {
            return;
        }
        assert_eq!(engine_name(), "");
        let mut w = OsWeb::new(None);
        let e = w.open(&(), "https://example.com/", Rect::new(0.0, 0.0, 10.0, 10.0)).err();
        assert_eq!(e.as_deref(), Some(UNSUPPORTED));
    }
}
