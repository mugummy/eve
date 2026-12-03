//! `eve --os-probe`: 창 하나에 OS 엔진(WebView2·WKWebView)으로 DRM 시험 페이지를 띄워 결과를 한 줄로 출력한다.
//! 크롬 엔진은 띄우지 않는다. 15초 안에 결과가 오지 않으면 실패 (CI에서 OS 웹뷰가 Eve 창 안에 열리는지도 이것으로 본다).

use std::process::ExitCode;
use std::time::{Duration, Instant};

use eve_osweb::{OsEvent, OsView, OsWeb, Rect, probe};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

const TIMEOUT: Duration = Duration::from_secs(15);

struct App {
    web: OsWeb,
    window: Option<Window>,
    view: Option<OsView>,
    started: Instant,
    code: u8,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Eve DRM 확인")
            .with_inner_size(winit::dpi::LogicalSize::new(640.0, 480.0));
        let window = match el.create_window(attrs) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("osweb: 창을 만들지 못했습니다: {e}");
                self.code = 1;
                return el.exit();
            }
        };
        let s = window.inner_size();
        match self.web.probe(&window, Rect::new(0.0, 0.0, s.width as f32, s.height as f32)) {
            Ok(v) => self.view = Some(v),
            Err(e) => {
                eprintln!("osweb: 웹뷰를 만들지 못했습니다: {e}");
                self.code = 1;
                return el.exit();
            }
        }
        self.window = Some(window);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        if matches!(ev, WindowEvent::CloseRequested) {
            self.code = 1;
            el.exit();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(v) = &self.view {
            for e in v.take_events() {
                if let OsEvent::Ipc(msg) = e {
                    match probe::parse(&msg) {
                        Some(p) => {
                            println!("{}", p.line());
                            self.code = 0;
                        }
                        None => {
                            eprintln!("osweb: 결과를 읽지 못했습니다: {msg}");
                            self.code = 1;
                        }
                    }
                    return el.exit();
                }
            }
        }
        if self.started.elapsed() > TIMEOUT {
            eprintln!("osweb: {}초 안에 결과가 오지 않았습니다", TIMEOUT.as_secs());
            self.code = 1;
            return el.exit();
        }
        el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(50)));
    }
}

pub fn run(profile: Option<std::path::PathBuf>) -> ExitCode {
    if !eve_osweb::supported() {
        eprintln!("{}", eve_osweb::view::UNSUPPORTED);
        return ExitCode::from(2);
    }
    let el = match EventLoop::new() {
        Ok(el) => el,
        Err(e) => {
            eprintln!("osweb: {e}");
            return ExitCode::FAILURE;
        }
    };
    // 시험용 데이터는 프로필 안 (없으면 임시 폴더)
    let dir = profile.unwrap_or_else(std::env::temp_dir).join("osweb-probe");
    let mut app = App { web: OsWeb::new(Some(dir)), window: None, view: None, started: Instant::now(), code: 1 };
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("osweb: {e}");
        return ExitCode::FAILURE;
    }
    // 웹뷰를 창보다 먼저 닫는다
    drop(app.view.take());
    ExitCode::from(app.code)
}
