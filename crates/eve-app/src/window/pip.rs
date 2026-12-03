//! 화면 속 화면(PiP): 작은 창에 영상만 (계획 3 Task 5·7).
//!
//! - 자리: 처음 열 때는 모니터 오른쪽 아래, 다음부터는 기억한 자리 (모니터 밖이면 안으로)
//! - 그리기: 메인 painter에 두 번째 표면으로 붙인다. 같은 GPU 장치·같은 텍스처 등록을 쓰므로
//!   페이지 화면을 복사하지 않고 영상 부분(`uv`)만 잘라 그린다
//! - 탭·공간을 바꿔도 그 페이지는 "보이는 페이지"로 남아 화면을 계속 받고, 잠들지 않는다

use std::sync::Arc;
use std::time::{Duration, Instant};

use eve_engine::PageId;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey};
use winit::window::{ResizeDirection, Window, WindowId, WindowLevel};

use crate::settings::PipPlace;
use crate::tabs::TabId;

/// 처음 열 때 가로 (실제 픽셀)
pub const PIP_DEFAULT_WIDTH: u32 = 480;
/// 가장 작은 가로
pub const PIP_MIN_WIDTH: u32 = 240;
/// 모니터 가장자리와의 여백
const MARGIN: i32 = 24;

/// 화면 속 화면 창의 자리. `monitor`는 (x, y, 가로, 세로) 실제 픽셀, `video_aspect`는 영상의 가로/세로.
/// 저장한 가로를 지키고 세로는 영상 비율을 따른다. 모니터 밖으로 나간 자리는 안으로 당긴다
pub fn place(saved: Option<PipPlace>, monitor: (i32, i32, u32, u32), video_aspect: f32) -> PipPlace {
    let (mx, my, mw, mh) = monitor;
    let aspect = if video_aspect.is_finite() && video_aspect > 0.05 { video_aspect } else { 16.0 / 9.0 };
    let mut w = saved.map_or(PIP_DEFAULT_WIDTH, |p| p.w).max(PIP_MIN_WIDTH);
    let height = |w: u32| (w as f32 / aspect).round().max(1.0) as u32;
    if w > mw || height(w) > mh {
        // 모니터보다 크면 모니터의 절반 (세로 영상은 세로 기준)
        w = (mw / 2).min((mh as f32 / 2.0 * aspect) as u32).max(1);
    }
    let h = height(w);
    let (x, y) = match saved {
        Some(p) => (p.x, p.y),
        None => (mx + mw as i32 - MARGIN - w as i32, my + mh as i32 - MARGIN - h as i32),
    };
    let x = x.clamp(mx, (mx + mw as i32 - w as i32).max(mx));
    let y = y.clamp(my, (my + mh as i32 - h as i32).max(my));
    PipPlace { x, y, w, h }
}

/// 페이지 안 영상 자리(CSS 픽셀 x, y, 가로, 세로)를 페이지 크기에 대한 0..1 좌표로. 화면 밖 부분은 잘라낸다
pub fn video_uv(rect: [f32; 4], page: [f32; 2]) -> egui::Rect {
    let [x, y, w, h] = rect;
    let (pw, ph) = (page[0].max(1.0), page[1].max(1.0));
    let c = |v: f32| v.clamp(0.0, 1.0);
    egui::Rect::from_min_max(egui::pos2(c(x / pw), c(y / ph)), egui::pos2(c((x + w) / pw), c((y + h) / ph)))
}

/// `media::VIDEO_RECT_JS`의 결과 `"x,y,w,h,innerW,innerH"`. 영상이 없거나 크기가 0이면 None
pub fn parse_video_rect(text: &str) -> Option<([f32; 4], [f32; 2])> {
    let v: Vec<f32> = text.split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    let [x, y, w, h, pw, ph] = v[..] else { return None };
    (w > 0.0 && h > 0.0 && pw > 0.0 && ph > 0.0).then_some(([x, y, w, h], [pw, ph]))
}

/// 영상 자리를 다시 물어보는 간격 (페이지를 스크롤해도 따라가게)
pub const RECT_EVERY: Duration = Duration::from_secs(2);
/// 이 안에 두 번 누르면 원래 탭으로
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// 가장자리에서 이만큼 안쪽을 끌면 크기 조절 (실제 픽셀)
const EDGE: f64 = 10.0;

/// PiP 창의 egui 뷰포트 (메인 painter 안에서 이 표면을 가른다)
pub fn viewport() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("eve-pip")
}

/// 보이는 페이지 목록에 PiP 페이지를 남긴다 (겹치지 않게)
pub fn keep_shown_page(page: Option<PageId>, shown: &mut Vec<PageId>) {
    if let Some(p) = page
        && !shown.contains(&p)
    {
        shown.push(p);
    }
}

/// PiP 페이지는 다른 탭·공간이어도 보이는 페이지로 남긴다 (화면을 계속 부르고 재우지 않는다)
pub fn keep_shown(pip: Option<&Pip>, shown: &mut Vec<PageId>) {
    keep_shown_page(pip.map(|p| p.page), shown);
}

/// PiP의 탭이 닫혔으면 PiP도 닫는다
pub fn pip_should_close(tab: Option<TabId>, open: &[TabId]) -> bool {
    tab.is_some_and(|t| !open.contains(&t))
}

/// 창 안에 비율을 지켜 가운데 놓은 영상 자리 (남는 곳은 검게)
pub fn fit(aspect: f32, w: f32, h: f32) -> egui::Rect {
    let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { w / h.max(1.0) };
    let (fw, fh) = if w / h.max(1.0) > aspect { (h * aspect, h) } else { (w, w / aspect) };
    egui::Rect::from_center_size(egui::pos2(w / 2.0, h / 2.0), egui::vec2(fw, fh))
}

/// PiP 창에서 일어난 일 중 앱이 할 것
#[derive(Debug, PartialEq)]
pub enum PipAction {
    None,
    Close,
    /// 원래 탭으로 가고 닫는다
    GoBack,
    TogglePlay,
    /// 자리나 크기가 바뀌었다 (설정에 저장)
    Placed(PipPlace),
    Redraw,
}

pub struct Pip {
    pub tab: TabId,
    pub page: PageId,
    /// 페이지 화면에서 영상이 있는 부분 (0..1)
    pub uv: egui::Rect,
    /// 영상 가로/세로
    pub aspect: f32,
    /// 영상을 그린 화면 수 (검은 화면은 세지 않는다. 연기 시험)
    pub painted: u64,
    /// 영상 자리를 마지막으로 물어본 때
    pub rect_asked: Instant,
    window: Arc<Window>,
    cursor: PhysicalPosition<f64>,
    last_press: Option<Instant>,
}

impl Pip {
    /// 장식 없는 항상 위 창을 만들어 메인 painter에 표면으로 붙인다
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        event_loop: &ActiveEventLoop,
        painter: &mut egui_wgpu::winit::Painter,
        tab: TabId,
        page: PageId,
        rect: [f32; 4],
        page_size: [f32; 2],
        saved: Option<PipPlace>,
        monitor: (i32, i32, u32, u32),
    ) -> Result<Pip, String> {
        let aspect = rect[2] / rect[3];
        let at = place(saved, monitor, aspect);
        let attrs = Window::default_attributes()
            .with_title("화면 속 화면 — Eve")
            .with_decorations(false)
            .with_resizable(true)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_position(PhysicalPosition::new(at.x, at.y))
            .with_inner_size(PhysicalSize::new(at.w, at.h))
            .with_min_inner_size(PhysicalSize::new(PIP_MIN_WIDTH / 2, PIP_MIN_WIDTH / 4));
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);
        pollster::block_on(painter.set_window(viewport(), Some(window.clone()))).map_err(|e| e.to_string())?;
        window.request_redraw();
        Ok(Pip {
            tab,
            page,
            uv: video_uv(rect, page_size),
            aspect,
            painted: 0,
            rect_asked: Instant::now(),
            window,
            cursor: PhysicalPosition::new(0.0, 0.0),
            last_press: None,
        })
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    /// 새 영상 자리 (스크롤했을 때)
    pub fn set_rect(&mut self, rect: [f32; 4], page_size: [f32; 2]) {
        let uv = video_uv(rect, page_size);
        if uv != self.uv {
            self.uv = uv;
            self.aspect = rect[2] / rect[3];
            self.window.request_redraw();
        }
    }

    /// 지금 창의 자리와 크기
    pub fn place_now(&self) -> Option<PipPlace> {
        let pos = self.window.outer_position().ok()?;
        let size = self.window.inner_size();
        Some(PipPlace { x: pos.x, y: pos.y, w: size.width, h: size.height })
    }

    /// 페이지 텍스처에서 영상 부분만 잘라 창에 그린다 (텍스처가 아직 없으면 검은 화면)
    pub fn paint(&mut self, painter: &mut egui_wgpu::winit::Painter, tex: Option<egui::TextureId>) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let (w, h) = (size.width as f32, size.height as f32);
        let mut prims = Vec::new();
        if let Some(id) = tex
            && self.uv.is_positive()
        {
            let mut mesh = egui::Mesh::with_texture(id);
            mesh.add_rect_with_uv(fit(self.aspect, w, h), self.uv, egui::Color32::WHITE);
            prims.push(egui::ClippedPrimitive {
                clip_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h)),
                primitive: egui::epaint::Primitive::Mesh(mesh),
            });
        }
        let drew = !prims.is_empty();
        // 1 point = 1 실제 픽셀로 그린다 (UI 글자가 없다)
        painter.paint_and_update_textures(
            viewport(),
            1.0,
            [0.0, 0.0, 0.0, 1.0],
            &prims,
            &mut Default::default(),
            Vec::new(),
            &self.window,
        );
        if drew {
            self.painted += 1;
        }
    }

    /// 창을 닫고 표면을 뗀다
    pub fn close(self, painter: &mut egui_wgpu::winit::Painter) {
        painter.gc_viewports(&[egui::ViewportId::ROOT].into_iter().collect());
        self.window.set_visible(false);
    }

    /// 창 이벤트: 끌어 옮기기, 가장자리 끌어 크기 바꾸기, 두 번 눌러 돌아가기, Esc 닫기, 스페이스 재생/멈춤
    pub fn on_event(&mut self, painter: &mut egui_wgpu::winit::Painter, event: &WindowEvent) -> PipAction {
        match event {
            WindowEvent::CloseRequested => PipAction::Close,
            WindowEvent::RedrawRequested => PipAction::Redraw,
            WindowEvent::Resized(size) => {
                if let (Some(w), Some(h)) =
                    (std::num::NonZeroU32::new(size.width), std::num::NonZeroU32::new(size.height))
                {
                    painter.on_window_resized(viewport(), w, h);
                }
                self.window.request_redraw();
                self.place_now().map_or(PipAction::None, PipAction::Placed)
            }
            WindowEvent::Moved(_) => self.place_now().map_or(PipAction::None, PipAction::Placed),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = *position;
                PipAction::None
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                let now = Instant::now();
                if self.last_press.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK) {
                    self.last_press = None;
                    return PipAction::GoBack;
                }
                self.last_press = Some(now);
                let size = self.window.inner_size();
                match edge(self.cursor, size) {
                    Some(dir) => {
                        let _ = self.window.drag_resize_window(dir);
                    }
                    None => {
                        let _ = self.window.drag_window();
                    }
                }
                PipAction::None
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                match &event.logical_key {
                    Key::Named(NamedKey::Escape) => PipAction::Close,
                    Key::Named(NamedKey::Space) => PipAction::TogglePlay,
                    _ => PipAction::None,
                }
            }
            _ => PipAction::None,
        }
    }
}

/// 포인터가 가장자리 근처면 그 방향으로 크기 조절
fn edge(p: PhysicalPosition<f64>, size: PhysicalSize<u32>) -> Option<ResizeDirection> {
    let (w, h) = (size.width as f64, size.height as f64);
    let (l, r, t, b) = (p.x < EDGE, p.x > w - EDGE, p.y < EDGE, p.y > h - EDGE);
    Some(match (l, r, t, b) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (_, true, true, _) => ResizeDirection::NorthEast,
        (true, _, _, true) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::West,
        (_, true, ..) => ResizeDirection::East,
        (_, _, true, _) => ResizeDirection::North,
        (.., true) => ResizeDirection::South,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_pip_sits_bottom_right_at_video_aspect() {
        let p = place(None, (0, 0, 1920, 1080), 16.0 / 9.0);
        assert_eq!((p.w, p.h), (480, 270));
        assert_eq!((p.x, p.y), (1920 - 24 - 480, 1080 - 24 - 270));
    }

    #[test]
    fn saved_position_off_screen_is_pulled_back() {
        let p = place(Some(PipPlace { x: 4000, y: -500, w: 640, h: 360 }), (0, 0, 1920, 1080), 16.0 / 9.0);
        assert!(p.x >= 0 && p.x + p.w as i32 <= 1920 && p.y >= 0 && p.y + p.h as i32 <= 1080, "{p:?}");
        assert_eq!(p.w, 640);
        // 두 번째 모니터(왼쪽, 음수 좌표)도 그 안에서
        let q = place(Some(PipPlace { x: -1500, y: 100, w: 640, h: 360 }), (-1920, 0, 1920, 1080), 16.0 / 9.0);
        assert_eq!((q.x, q.y), (-1500, 100));
    }

    #[test]
    fn size_stays_sane() {
        let tiny = place(Some(PipPlace { x: 0, y: 0, w: 50, h: 30 }), (0, 0, 1920, 1080), 16.0 / 9.0);
        assert_eq!(tiny.w, PIP_MIN_WIDTH);
        let huge = place(Some(PipPlace { x: 0, y: 0, w: 5000, h: 3000 }), (0, 0, 1920, 1080), 16.0 / 9.0);
        assert_eq!(huge.w, 960, "모니터보다 크면 모니터 가로의 절반");
        let tall = place(None, (0, 0, 1920, 1080), 9.0 / 16.0);
        assert_eq!((tall.w, tall.h), (480, 853), "세로 영상도 비율대로");
    }

    #[test]
    fn video_uv_is_relative_and_clipped() {
        let uv = video_uv([100.0, 50.0, 400.0, 225.0], [800.0, 600.0]);
        assert_eq!(uv, egui::Rect::from_min_max(egui::pos2(0.125, 50.0 / 600.0), egui::pos2(0.625, 275.0 / 600.0)));
        let clipped = video_uv([-100.0, 0.0, 400.0, 300.0], [800.0, 600.0]);
        assert_eq!(clipped.min.x, 0.0);
        assert_eq!(clipped.max.x, 0.375);
    }

    #[test]
    fn pip_page_stays_shown_after_switching_tabs() {
        let mut shown = vec![PageId(2)];
        keep_shown_page(Some(PageId(7)), &mut shown);
        assert_eq!(shown, vec![PageId(2), PageId(7)]);
        keep_shown_page(Some(PageId(2)), &mut shown);
        assert_eq!(shown.len(), 2, "겹치지 않는다");
        keep_shown_page(None, &mut shown);
        assert_eq!(shown.len(), 2);
    }

    #[test]
    fn pip_closes_with_its_tab() {
        assert!(pip_should_close(Some(3), &[1, 2]));
        assert!(!pip_should_close(Some(1), &[1, 2]));
        assert!(!pip_should_close(None, &[1]), "열린 PiP가 없으면 닫을 것도 없다");
    }

    #[test]
    fn video_is_letterboxed_in_the_window() {
        let r = fit(16.0 / 9.0, 480.0, 480.0);
        assert_eq!((r.width(), r.height()), (480.0, 270.0));
        assert_eq!(r.min.y, 105.0, "위아래가 같게");
        let tall = fit(16.0 / 9.0, 1600.0, 450.0);
        assert_eq!((tall.width(), tall.height()), (800.0, 450.0));
    }

    #[test]
    fn edges_resize_and_the_middle_moves() {
        let size = PhysicalSize::new(480, 270);
        assert_eq!(edge(PhysicalPosition::new(240.0, 135.0), size), None);
        assert_eq!(edge(PhysicalPosition::new(475.0, 265.0), size), Some(ResizeDirection::SouthEast));
        assert_eq!(edge(PhysicalPosition::new(2.0, 135.0), size), Some(ResizeDirection::West));
    }

    #[test]
    fn video_rect_text_is_parsed() {
        assert_eq!(parse_video_rect("8,8,640,360,1280,800"), Some(([8.0, 8.0, 640.0, 360.0], [1280.0, 800.0])));
        assert_eq!(parse_video_rect(""), None);
        assert_eq!(parse_video_rect("1,2,0,0,1280,800"), None, "크기가 0인 영상은 없는 것으로");
    }
}
