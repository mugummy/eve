//! 화면 속 화면(PiP): 작은 창에 영상만 (계획 3 Task 5·7).
//! 이 파일의 앞부분은 자리 계산: 처음 열 때는 모니터 오른쪽 아래, 다음부터는 기억한 자리 (모니터 밖이면 안으로).

use crate::settings::PipPlace;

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
    fn video_rect_text_is_parsed() {
        assert_eq!(parse_video_rect("8,8,640,360,1280,800"), Some(([8.0, 8.0, 640.0, 360.0], [1280.0, 800.0])));
        assert_eq!(parse_video_rect(""), None);
        assert_eq!(parse_video_rect("1,2,0,0,1280,800"), None, "크기가 0인 영상은 없는 것으로");
    }
}
