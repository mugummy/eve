//! OS 웹뷰 자리. 웹뷰는 자식 창이라 Eve가 그린 패널·팔레트 위에 올라온다:
//! 패널과 겹치면 웹뷰를 그만큼 줄여 패널 옆에 두고, 남는 자리가 너무 작으면 잠시 숨긴다.

/// 사각형 (왼쪽 위 x·y, 폭·높이)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn right(&self) -> f32 {
        self.x + self.w
    }

    fn bottom(&self) -> f32 {
        self.y + self.h
    }

    fn area(&self) -> f32 {
        self.w.max(0.0) * self.h.max(0.0)
    }

    fn overlaps(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

/// 옆으로 비킬 때의 가산점
const SIDE_BONUS: f32 = 1.25;
/// 이보다 작게 남으면 숨긴다 (페이지 넓이에 대한 비율)
const MIN_SHARE: f32 = 0.4;

/// `page`에서 `covers`를 모두 피해 남는 가장 넓은 사각형. 너무 작으면 `None`
pub fn carve(page: Rect, covers: &[Rect]) -> Option<Rect> {
    let mut r = page;
    for c in covers {
        if !r.overlaps(c) {
            continue;
        }
        // 덮개의 네 옆 중 남는 자리가 가장 넓은 쪽. 높이를 그대로 두는 옆쪽을 25% 더 쳐 준다 (영상이 덜 줄어든다)
        let sides = [
            (Rect::new(r.x, r.y, c.x - r.x, r.h), SIDE_BONUS), // 왼쪽
            (Rect::new(c.right(), r.y, r.right() - c.right(), r.h), SIDE_BONUS), // 오른쪽
            (Rect::new(r.x, r.y, r.w, c.y - r.y), 1.0),        // 위
            (Rect::new(r.x, c.bottom(), r.w, r.bottom() - c.bottom()), 1.0), // 아래
        ];
        r = sides
            .into_iter()
            .filter(|(s, _)| s.w > 0.0 && s.h > 0.0)
            .max_by(|(a, ka), (b, kb)| (a.area() * ka).total_cmp(&(b.area() * kb)))?
            .0;
    }
    (r.area() >= page.area() * MIN_SHARE).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: Rect = Rect::new(260.0, 8.0, 1000.0, 780.0);

    #[test]
    fn nothing_over_page_keeps_it() {
        assert_eq!(carve(PAGE, &[]), Some(PAGE));
        // 사이드바 안의 패널은 페이지와 안 겹친다
        assert_eq!(carve(PAGE, &[Rect::new(10.0, 100.0, 240.0, 300.0)]), Some(PAGE));
    }

    #[test]
    fn side_panel_pushes_page_aside() {
        // 사이드바 아래 버튼에서 페이지 쪽으로 튀어나온 패널 (폭 320)
        let panel = Rect::new(68.0, 434.0, 320.0, 308.0);
        assert_eq!(carve(PAGE, &[panel]), Some(Rect::new(388.0, 8.0, 872.0, 780.0)));
        // 위쪽 탭 줄의 패널: 오른쪽 위에서 내려온다 → 왼쪽이 가장 넓다
        let top = Rect::new(804.0, 52.0, 320.0, 308.0);
        assert_eq!(carve(PAGE, &[top]), Some(Rect::new(260.0, 8.0, 544.0, 780.0)));
    }

    #[test]
    fn big_centered_overlay_hides_it() {
        // 가운데 큰 팔레트: 어느 쪽도 40%가 안 남는다
        let palette = Rect::new(400.0, 60.0, 720.0, 600.0);
        assert_eq!(carve(PAGE, &[palette]), None);
    }
}
