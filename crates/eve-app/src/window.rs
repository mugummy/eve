//! 창 모드: winit 창 하나에 Servo WebView 하나를 띄운다.
//!
//! 0단계 목표는 "Servo로 웹 페이지를 창에 표시"다. 탭·주소창·유리 UI는 1단계에서 이 위에 올린다.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;

use euclid::Scale;
use eve_engine::EngineOptions;
use eve_engine::servo_backend::{self, servo};
use servo::{
    DevicePoint, EventLoopWaker, InputEvent, MouseButton, MouseButtonAction, MouseButtonEvent, MouseMoveEvent,
    RenderingContext, Servo, WebView, WebViewBuilder, WebViewDelegate, WheelDelta, WheelEvent, WheelMode,
    WindowRenderingContext,
};
use url::Url;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowId};

pub fn run(url: String, options: EngineOptions) -> Result<(), Box<dyn Error>> {
    servo_backend::install_crypto_provider();
    let url = Url::parse(&url)?;
    let event_loop = EventLoop::with_user_event().build()?;
    let mut app = App::Starting { waker: Waker(event_loop.create_proxy()), url, options };
    event_loop.run_app(&mut app)?;
    Ok(())
}

struct State {
    window: Window,
    servo: Servo,
    context: Rc<WindowRenderingContext>,
    webview: RefCell<Option<WebView>>,
    cursor: Cell<DevicePoint>,
}

impl WebViewDelegate for State {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.window.request_redraw();
    }
    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        let title = title.filter(|t| !t.trim().is_empty());
        self.window.set_title(&title.map(|t| format!("{t} — Eve")).unwrap_or_else(|| "Eve".into()));
    }
}

enum App {
    Starting { waker: Waker, url: Url, options: EngineOptions },
    Running(Rc<State>),
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let App::Starting { waker, url, options } = self else { return };
        let attrs =
            Window::default_attributes().with_title("Eve").with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0));
        let window = event_loop.create_window(attrs).expect("창을 만들 수 없습니다");
        let context = Rc::new(
            WindowRenderingContext::new(
                event_loop.display_handle().expect("디스플레이 핸들"),
                window.window_handle().expect("창 핸들"),
                window.inner_size(),
            )
            .expect("렌더링 영역을 만들 수 없습니다"),
        );
        let _ = context.make_current();
        let servo = servo_backend::build_servo(Box::new(waker.clone()), options);
        let state = Rc::new(State {
            window,
            servo,
            context,
            webview: RefCell::new(None),
            cursor: Cell::new(DevicePoint::zero()),
        });
        let webview = WebViewBuilder::new(&state.servo, state.context.clone() as Rc<dyn RenderingContext>)
            .url(url.clone())
            .hidpi_scale_factor(Scale::new(state.window.scale_factor() as f32))
            .delegate(state.clone())
            .build();
        *state.webview.borrow_mut() = Some(webview);
        *self = App::Running(state);
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: Wake) {
        if let App::Running(s) = self {
            s.servo.spin_event_loop();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let App::Running(s) = self else { return };
        s.servo.spin_event_loop();
        let webview = s.webview.borrow();
        let Some(webview) = webview.as_ref() else { return };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => {
                webview.paint();
                s.context.present();
            }
            WindowEvent::Resized(size) => webview.resize(size),
            WindowEvent::CursorMoved { position, .. } => {
                let p = DevicePoint::new(position.x as f32, position.y as f32);
                s.cursor.set(p);
                webview.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(p.into())));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    winit::event::MouseButton::Left => MouseButton::Primary,
                    winit::event::MouseButton::Right => MouseButton::Secondary,
                    winit::event::MouseButton::Middle => MouseButton::Auxiliary,
                    winit::event::MouseButton::Back => MouseButton::Back,
                    winit::event::MouseButton::Forward => MouseButton::Forward,
                    winit::event::MouseButton::Other(_) => return,
                };
                let action =
                    if state == ElementState::Pressed { MouseButtonAction::Down } else { MouseButtonAction::Up };
                webview.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(
                    action,
                    button,
                    s.cursor.get().into(),
                )));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y, mode) = match delta {
                    MouseScrollDelta::LineDelta(dx, dy) => {
                        ((dx * 76.0) as f64, (dy * 76.0) as f64, WheelMode::DeltaLine)
                    }
                    MouseScrollDelta::PixelDelta(d) => (d.x, d.y, WheelMode::DeltaPixel),
                };
                webview.notify_input_event(InputEvent::Wheel(WheelEvent::new(
                    WheelDelta { x, y, z: 0.0, mode },
                    s.cursor.get().into(),
                )));
            }
            _ => {}
        }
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
