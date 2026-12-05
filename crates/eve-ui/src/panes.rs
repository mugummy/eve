//! 타일 배치와 링크 미리보기(Peek) 화면 (`docs/design.md` 4.5·4.6).
//!
//! 이 모듈은 자리만 정하고 테두리·버튼을 그린다. 각 자리에 웹 페이지를 채우는 일은 앱이 한다.
//!
//! ```text
//! 2개           3개                4개
//! ┌────┬────┐   ┌────┬────┐       ┌────┬────┐
//! │ A  │ B  │   │ A  │ B  │       │ A  │ B  │
//! │    │    │   │    ├────┤       ├────┼────┤
//! │    │    │   │    │ C  │       │ C  │ D  │
//! └────┴────┘   └────┴────┘       └────┴────┘
//! ```

use egui::{Align2, Color32, CornerRadius, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::icons::{self, Icon};
use crate::tokens::{lerp, motion, radius};

pub const MAX_TILES: usize = 4;
/// 타일 사이 간격 (이 틈의 가운데를 끌어 비율을 바꾼다)
const GAP: f32 = 8.0;
const MIN_RATIO: f32 = 0.2;

/// 타일 `n`개(1~4)의 자리. `ratio[0]`은 가로 나눔, `ratio[1]`은 세로 나눔 비율
pub fn layout(area: Rect, n: usize, ratio: [f32; 2]) -> Vec<Rect> {
    let rx = ratio[0].clamp(MIN_RATIO, 1.0 - MIN_RATIO);
    let ry = ratio[1].clamp(MIN_RATIO, 1.0 - MIN_RATIO);
    let x = area.min.x + (area.width() - GAP) * rx;
    let y = area.min.y + (area.height() - GAP) * ry;
    let (l, r) =
        (Rect::from_min_max(area.min, pos2(x, area.max.y)), Rect::from_min_max(pos2(x + GAP, area.min.y), area.max));
    let top = |c: Rect| Rect::from_min_max(c.min, pos2(c.max.x, y));
    let bottom = |c: Rect| Rect::from_min_max(pos2(c.min.x, y + GAP), c.max);
    match n {
        0 | 1 => vec![area],
        2 => vec![l, r],
        3 => vec![l, top(r), bottom(r)],
        _ => vec![top(l), top(r), bottom(l), bottom(r)],
    }
}

/// 끌어 놓은 탭 `new`를 지금 탭 `active` 옆에 더한 타일 목록. `left`면 왼쪽(앞), 아니면 오른쪽(뒤).
/// 타일이 아니면(`tiles`가 비면) 지금 탭과 둘. 가득 찼거나 이미 있으면 그대로
pub fn insert_tile<T: Copy + PartialEq>(tiles: &[T], active: T, new: T, left: bool) -> Vec<T> {
    let mut v: Vec<T> = if tiles.is_empty() { vec![active] } else { tiles.to_vec() };
    if v.contains(&new) || v.len() >= MAX_TILES {
        return tiles.to_vec();
    }
    let at = match v.iter().position(|t| *t == active) {
        Some(k) if left => k,
        Some(k) => k + 1,
        None => v.len(),
    };
    v.insert(at, new);
    v
}

/// 타일 화면에서 사용자가 한 일
#[derive(Debug, PartialEq)]
pub enum PaneAction {
    /// k번째 타일에서 빼기
    Remove(usize),
    /// 비율이 바뀌었다 (저장)
    Ratio,
}

/// 타일 테두리(포커스된 타일만 강조색), 구분선 끌기, 타일마다 "빼기" 버튼
pub fn chrome(
    ui: &mut Ui,
    lk: &Look,
    area: Rect,
    panes: &[Rect],
    focused: usize,
    ratio: &mut [f32; 2],
) -> Vec<PaneAction> {
    let mut out = Vec::new();
    let n = panes.len();
    if n < 2 {
        return out;
    }
    // 구분선: 세로선(가로 비율)과, 3·4개일 때 가로선(세로 비율)
    let vx = panes[0].max.x + GAP / 2.0;
    let mut bars = vec![(Rect::from_center_size(pos2(vx, area.center().y), vec2(GAP, area.height())), 0usize)];
    if n >= 3 {
        let hy = panes[1].max.y + GAP / 2.0;
        let span = if n == 3 { Rect::from_min_max(pos2(vx, area.min.y), area.max) } else { area };
        bars.push((Rect::from_center_size(pos2(span.center().x, hy), vec2(span.width(), GAP)), 1));
    }
    for (bar, axis) in bars {
        let id = Id::unique(("eve-tile-div", axis));
        let r = ui.interact(bar, id, Sense::CLICK | Sense::DRAG);
        let hot = r.hovered() || r.dragged();
        let t = ui.ctx().animate_bool_with_time(id, hot, motion::color());
        if t > 0.0 {
            let line = if axis == 0 {
                Rect::from_center_size(bar.center(), vec2(2.0, (bar.height() * 0.1).clamp(32.0, 64.0)))
            } else {
                Rect::from_center_size(bar.center(), vec2((bar.width() * 0.1).clamp(32.0, 64.0), 2.0))
            };
            ui.painter().rect_filled(line, 1.0_f32, lk.accent.gamma_multiply(t));
        }
        let r = r.on_hover_cursor(if axis == 0 {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::ResizeVertical
        });
        if r.double_clicked() {
            ratio[axis] = 0.5;
            out.push(PaneAction::Ratio);
        } else if r.dragged()
            && let Some(p) = r.interact_pointer_pos()
        {
            let v = if axis == 0 {
                (p.x - area.min.x) / area.width().max(1.0)
            } else {
                (p.y - area.min.y) / area.height().max(1.0)
            };
            ratio[axis] = v.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
            out.push(PaneAction::Ratio);
        }
    }
    let p = ui.painter().clone();
    for (k, pane) in panes.iter().enumerate() {
        if k == focused {
            p.rect_stroke(*pane, layout_radius(), Stroke::new(1.5_f32, lk.accent), StrokeKind::Outside);
        }
        // 마우스를 올린 타일의 오른쪽 위에 "타일에서 빼기"
        if ui.rect_contains_pointer(*pane) {
            let b = Rect::from_min_size(pos2(pane.max.x - 34.0, pane.min.y + 8.0), vec2(26.0, 26.0));
            let id = Id::unique(("eve-tile-x", k));
            let r = ui.interact(b, id, Sense::click());
            let h = ui.ctx().animate_bool_with_time(id, r.hovered(), motion::color());
            lk.card(&p, b, 13, Depth::Float);
            icons::paint(&p, b.shrink(7.0), Icon::Close, lerp(lk.text_dim, lk.text, h));
            if r.on_hover_text("타일에서 빼기 (탭은 남음)").clicked() {
                out.push(PaneAction::Remove(k));
            }
        }
    }
    out
}

fn layout_radius() -> CornerRadius {
    CornerRadius::same(crate::tokens::radius::page() as u8)
}

/// 덮개 버튼 자리 (페이지로 가는 마우스에서 빼야 하는 곳)
pub fn covers(panes: &[Rect], pointer: Option<egui::Pos2>) -> Vec<Rect> {
    if panes.len() < 2 {
        return Vec::new();
    }
    panes
        .iter()
        .filter(|p| pointer.is_some_and(|q| p.contains(q)))
        .map(|p| Rect::from_min_size(pos2(p.max.x - 34.0, p.min.y + 8.0), vec2(26.0, 26.0)))
        .collect()
}

/// Peek 카드에서 사용자가 한 일
#[derive(Debug, PartialEq)]
pub struct PeekOut {
    /// 웹 페이지를 그릴 자리
    pub page: Rect,
    /// 카드 전체 (이 바깥을 누르면 닫힌다)
    pub card: Rect,
    pub close: bool,
    pub to_tab: bool,
    pub to_tile: bool,
}

const PEEK_BAR: f32 = 44.0;

/// Peek: 페이지 위에 창 폭 80% 카드로 띄우고 뒤를 어둡게. 오른쪽 위에 탭으로 열기·옆에 타일로·닫기
pub fn peek(ui: &mut Ui, lk: &Look, screen: Rect, title: &str, url: &str) -> PeekOut {
    let t = ui.ctx().animate_bool_with_time(Id::unique("eve-peek-in"), true, motion::medium());
    let scrim = ui.interact(screen, Id::unique("eve-peek-scrim"), Sense::CLICK);
    ui.painter().rect_filled(screen, 0.0_f32, Color32::from_black_alpha((110.0 * t) as u8));
    let size = vec2(screen.width() * 0.8, screen.height() * 0.86);
    // 살짝 아래에서 떠오른다
    let card = Rect::from_center_size(screen.center() + vec2(0.0, 12.0 * (1.0 - t)), size * (0.97 + 0.03 * t));
    let p = ui.painter().clone();
    lk.card(&p, card, radius::float(), Depth::Float);

    let bar = Rect::from_min_size(card.min, vec2(card.width(), PEEK_BAR));
    let buttons: [(&str, Icon, &str); 3] = [
        ("탭으로 열기", Icon::Plus, "tab"),
        ("옆에 타일로 열기", Icon::Split, "tile"),
        ("닫기 (Esc)", Icon::Close, "close"),
    ];
    let mut out = PeekOut { page: Rect::NOTHING, card, close: false, to_tab: false, to_tile: false };
    let mut x = bar.max.x - 8.0;
    for (label, icon, key) in buttons.iter().rev() {
        x -= 32.0;
        let b = Rect::from_min_size(pos2(x, bar.center().y - 16.0), vec2(32.0, 32.0));
        let id = Id::unique(("eve-peek-btn", *key));
        let r = ui.interact(b, id, Sense::click());
        let h = ui.ctx().animate_bool_with_time(id, r.hovered(), motion::color());
        p.rect_filled(b, radius::control(), lerp(Color32::TRANSPARENT, lk.hover, h));
        icons::paint(&p, Rect::from_center_size(b.center(), vec2(16.0, 16.0)), *icon, lerp(lk.text_dim, lk.text, h));
        if r.on_hover_text(*label).clicked() {
            match *key {
                "tab" => out.to_tab = true,
                "tile" => out.to_tile = true,
                _ => out.close = true,
            }
        }
        x -= 2.0;
    }
    let text_r = Rect::from_min_max(pos2(bar.min.x + 16.0, bar.min.y), pos2(x - 8.0, bar.max.y));
    let shown = if title.trim().is_empty() { crate::chrome::short_url(url) } else { title.to_string() };
    let pc = p.with_clip_rect(text_r);
    pc.text(pos2(text_r.min.x, bar.center().y - 7.0), Align2::LEFT_CENTER, shown, crate::tokens::font(13.0), lk.text);
    pc.text(
        pos2(text_r.min.x, bar.center().y + 9.0),
        Align2::LEFT_CENTER,
        crate::chrome::short_url(url),
        crate::tokens::font(11.0),
        lk.text_faint,
    );
    out.page = Rect::from_min_max(pos2(card.min.x + 6.0, bar.max.y), card.max - vec2(6.0, 6.0));
    if scrim.clicked() && !ui.rect_contains_pointer(card) {
        out.close = true;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(1008.0, 608.0))
    }

    #[test]
    fn layouts_fill_without_overlap() {
        for n in 1..=4 {
            let rs = layout(area(), n, [0.5, 0.5]);
            assert_eq!(rs.len(), n);
            for (i, a) in rs.iter().enumerate() {
                assert!(area().contains_rect(*a), "{n}: {a:?}");
                for b in &rs[i + 1..] {
                    assert!(!a.intersects(b.shrink(0.5)), "{n}: {a:?} {b:?}");
                }
            }
            // 면적의 합 + 틈 = 전체
            let sum: f32 = rs.iter().map(|r| r.area()).sum();
            assert!(sum <= area().area() && sum > area().area() * 0.97, "{n}");
        }
    }

    #[test]
    fn insert_tile_beside_active() {
        // 타일이 아니면 지금 탭과 둘
        assert_eq!(insert_tile(&[], 1, 7, false), vec![1, 7]);
        assert_eq!(insert_tile(&[], 1, 7, true), vec![7, 1]);
        // 타일이면 지금 칸 옆에
        assert_eq!(insert_tile(&[1, 2, 3], 2, 7, true), vec![1, 7, 2, 3]);
        assert_eq!(insert_tile(&[1, 2, 3], 2, 7, false), vec![1, 2, 7, 3]);
        // 가득 찼거나 이미 있으면 그대로
        assert_eq!(insert_tile(&[1, 2, 3, 4], 2, 7, false), vec![1, 2, 3, 4]);
        assert_eq!(insert_tile(&[1, 2], 1, 2, true), vec![1, 2]);
        // 지금 탭이 타일에 없으면 끝에
        assert_eq!(insert_tile(&[1, 2], 5, 7, true), vec![1, 2, 7]);
    }

    #[test]
    fn ratio_moves_split_and_is_clamped() {
        let rs = layout(area(), 2, [0.7, 0.5]);
        assert!((rs[0].width() - 700.0).abs() < 1.0);
        let rs = layout(area(), 2, [0.01, 0.5]);
        assert!(rs[0].width() >= 199.0, "너무 좁아지지 않게");
        let rs = layout(area(), 3, [0.5, 0.3]);
        assert!(rs[1].height() < rs[2].height());
    }
}
