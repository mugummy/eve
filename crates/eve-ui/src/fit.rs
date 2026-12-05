//! 떠 있는 카드를 화면 안에 두는 자리 잡기. 카드가 화면보다 높으면 위에 붙이고 휠로 넘긴다
//! (가장 작은 창 640×400에서도 패널의 모든 줄을 쓸 수 있게).

use egui::{Id, Rect, Ui, UiBuilder, pos2, vec2};

/// 화면 가장자리 여백
const EDGE: f32 = 8.0;

/// 화면 안으로 민 x·y (카드가 화면보다 크면 왼쪽·위에 붙인다. `clamp`처럼 min > max로 멈추지 않는다)
pub(crate) fn clamp_xy(screen: Rect, x: f32, y: f32, w: f32, h: f32) -> (f32, f32) {
    let x = x.min(screen.max.x - EDGE - w).max(screen.min.x + EDGE);
    let y = y.min(screen.max.y - EDGE - h).max(screen.min.y + EDGE);
    (x, y)
}

/// 카드 자리와 보이는 자리. 높이가 화면에 들어가면 둘이 같다. 아니면 보이는 자리는 화면 높이,
/// 카드는 넘긴 만큼 위로 올라간다 (넘긴 양은 `id`로 기억하고, 보이는 자리 위의 휠로 바꾼다)
pub(crate) fn place(ui: &Ui, screen: Rect, id: Id, x: f32, y: f32, w: f32, h: f32) -> (Rect, Rect) {
    let (x, y) = clamp_xy(screen, x, y, w, h);
    let room = screen.height() - EDGE * 2.0;
    if h <= room {
        let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
        ui.data_mut(|d| d.remove::<f32>(id));
        return (r, r);
    }
    let shown = Rect::from_min_size(pos2(x, screen.min.y + EDGE), vec2(w, room));
    let mut off = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let over = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| shown.contains(p)));
    if over {
        // 쓴 만큼 지운다 (뒤의 다른 스크롤 영역이 또 받지 않게)
        off -= ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
    }
    let off = off.clamp(0.0, h - room);
    ui.data_mut(|d| d.insert_temp(id, off));
    (Rect::from_min_size(pos2(x, shown.min.y - off), vec2(w, h)), shown)
}

/// 보이는 자리로 잘라 그리는 자식 Ui (밖의 줄은 보이지도 눌리지도 않는다)
pub(crate) fn clipped(ui: &mut Ui, shown: Rect) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().max_rect(shown));
    child.set_clip_rect(shown.intersect(ui.clip_rect()));
    child
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_never_panics_when_the_card_is_bigger_than_the_screen() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 400.0));
        assert_eq!(clamp_xy(screen, 300.0, 300.0, 100.0, 100.0), (300.0, 292.0));
        assert_eq!(clamp_xy(screen, 300.0, 300.0, 100.0, 600.0), (300.0, 8.0), "높으면 위에 붙인다");
        assert_eq!(clamp_xy(screen, 600.0, 0.0, 900.0, 50.0), (8.0, 8.0), "넓으면 왼쪽에 붙인다");
    }
}
