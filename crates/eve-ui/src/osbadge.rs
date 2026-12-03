//! OS 엔진 배지: 지금 탭이 OS 엔진(Edge·Safari)으로 열려 있음을 알린다. 누르면 크롬 엔진으로 되돌린다.

use egui::{Align2, Id, Rect, Sense, Ui, pos2, vec2};

use crate::backdrop::Look;
use crate::icons::{self, Icon};
use crate::tokens::{lerp, motion, radius};

/// 이름이 보이는 배지의 너비 (세로 탭 주소칸·가로 탭 도구 줄)
pub const WIDE_W: f32 = 60.0;

/// 배지. `wide`면 재생 표시와 엔진 이름, 아니면 재생 표시만 (좁은 레일). 눌렸으면 true
pub(crate) fn badge(ui: &mut Ui, lk: &Look, r: Rect, engine: &str, wide: bool) -> bool {
    let id = Id::unique(("eve-os-badge", r.min.x as i32, r.min.y as i32));
    let resp = ui.interact(r, id, Sense::click());
    let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), motion::color());
    let p = ui.painter();
    let fill = lerp(lk.accent.gamma_multiply(0.16), lk.accent.gamma_multiply(0.28), h);
    p.rect_filled(r, if wide { (r.height() / 2.0) as u8 } else { radius::control() }, fill);
    let color = lerp(lk.accent, lk.text, h * 0.4);
    if wide {
        let icon = Rect::from_center_size(pos2(r.min.x + 14.0, r.center().y), vec2(12.0, 12.0));
        icons::paint(p, icon, Icon::Play, color);
        p.with_clip_rect(r).text(
            pos2(icon.max.x + 5.0, r.center().y),
            Align2::LEFT_CENTER,
            engine,
            crate::tokens::font(11.0),
            color,
        );
    } else {
        icons::paint(p, Rect::from_center_size(r.center(), vec2(16.0, 16.0)), Icon::Play, color);
    }
    resp.on_hover_text(format!("{engine} 엔진으로 보는 중 (저작권 보호 영상) · 누르면 크롬 엔진으로")).clicked()
}

#[cfg(test)]
mod tests {
    use crate::chrome::tests::{click_at, frames_full};
    use crate::chrome::{Action, ChromeState, TabLayout};
    use crate::command::Command;
    use egui::{Rect, pos2};

    const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

    fn layouts() -> [(TabLayout, bool); 3] {
        [(TabLayout::Vertical, true), (TabLayout::Vertical, false), (TabLayout::Top, false)]
    }

    fn state(layout: TabLayout, expanded: bool) -> ChromeState {
        let mut st = ChromeState::default();
        st.layout = layout;
        st.sidebar_expanded = expanded;
        st
    }

    #[test]
    fn badge_shows_only_for_os_engine_tabs() {
        for (layout, expanded) in layouts() {
            let mut st = state(layout, expanded);
            frames_full(SIZE, &mut st, None, None, None, None, vec![vec![]; 2]);
            assert_eq!(st.os_anchor, Rect::NOTHING, "{layout:?} {expanded}: 크롬 엔진 탭에는 배지가 없다");
        }
    }

    #[test]
    fn badge_fits_beside_other_buttons_and_goes_back_to_chrome() {
        let dl = crate::downloads::tests::shown_view();
        let ext = crate::extbar::ExtBarView {
            entries: vec![crate::extbar::ExtEntryView {
                ext: "a".into(),
                name: "a".into(),
                title: "a 열기".into(),
                icon: crate::icons::Icon::Note,
                panel: vec![],
            }],
            commands: vec![],
        };
        for (layout, expanded) in layouts() {
            let mut st = state(layout, expanded);
            let shots = frames_full(SIZE, &mut st, Some(&dl), None, Some(&ext), Some("Safari"), vec![vec![]; 2]);
            let b = st.os_anchor;
            assert!(b.is_positive(), "{layout:?} {expanded}: 배지 자리");
            assert!(Rect::from_min_size(pos2(0.0, 0.0), SIZE).contains_rect(b), "{layout:?} {expanded}: 화면 안");
            for (name, other) in [("다운로드", st.dl_anchor), ("확장", st.ext_anchor)] {
                assert!(
                    !other.is_positive() || b.intersect(other).area() <= 0.0,
                    "{layout:?} {expanded}: {name} 버튼과 겹침 {b:?} {other:?}"
                );
            }
            // 주소 글자와 겹치지 않는다 (세로 탭: 주소칸 안의 글)
            let last = shots.last().expect("한 장");
            for (t, r, clip) in last.texts.iter().filter(|(t, ..)| t == "github.com") {
                let shown = r.intersect(*clip);
                assert!(
                    !shown.is_positive() || shown.intersect(b).area() <= 0.0,
                    "{layout:?} {expanded}: {t} 글과 겹침 {shown:?} {b:?}"
                );
            }
            let shots = frames_full(SIZE, &mut st, Some(&dl), None, Some(&ext), Some("Safari"), click_at(b.center()));
            let clicked =
                shots.iter().flat_map(|s| s.actions.iter()).any(|a| *a == Action::Command(Command::BackToChrome));
            assert!(clicked, "{layout:?} {expanded}: 누르면 크롬 엔진으로");
        }
    }
}
