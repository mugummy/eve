//! 사이트 부스트의 화면: 요소 고르기 배너.

use egui::{Id, Rect, Sense, Ui, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::chrome::Action;
use crate::command::Command;

/// 배너 글
pub const BANNER: &str = "숨길 부분을 누르세요 · Esc로 끝내기";

/// 요소 고르기 중 페이지 위 가운데의 배너. 돌려준 자리는 덮개 (페이지로 클릭이 가지 않는다)
pub(crate) fn banner(ui: &mut Ui, lk: &Look, page: Rect, out: &mut Vec<Action>) -> Rect {
    let p = ui.painter().clone();
    let g = p.layout_no_wrap(BANNER.to_string(), crate::tokens::font(13.0), lk.text);
    let bg = p.layout_no_wrap("끝내기".to_string(), crate::tokens::font(12.0), lk.on_accent);
    let w = (g.size().x + bg.size().x + 20.0 + 16.0 + 24.0 + 10.0).min(page.width() - 16.0);
    let h = 40.0;
    let x = (page.center().x - w / 2.0).max(page.min.x + 8.0);
    let r = Rect::from_min_size(pos2(x, page.min.y + 12.0), vec2(w, h));
    lk.card(&p, r, (h / 2.0) as u8, Depth::Float);
    let _ = ui.interact(r, Id::unique("eve-zap-banner"), Sense::click());
    let btn =
        Rect::from_min_size(pos2(r.max.x - 8.0 - bg.size().x - 20.0, r.min.y + 8.0), vec2(bg.size().x + 20.0, 24.0));
    let tr = Rect::from_min_max(pos2(r.min.x + 16.0, r.min.y), pos2(btn.min.x - 8.0, r.max.y));
    p.with_clip_rect(tr).galley(pos2(tr.min.x, r.center().y - g.size().y / 2.0), g, lk.text);
    let resp = ui.interact(btn, Id::unique("eve-zap-end"), Sense::click());
    p.rect_filled(btn, 12.0_f32, if resp.hovered() { lk.accent.gamma_multiply(0.85) } else { lk.accent });
    p.galley(pos2(btn.min.x + 10.0, btn.center().y - bg.size().y / 2.0), bg, lk.on_accent);
    if resp.on_hover_text("요소 고르기 끝내기 (Esc)").clicked() {
        out.push(Action::Command(Command::ZapEnd));
    }
    r
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::chrome::tests::{click_at, frames_tweak};
    use crate::chrome::{Action, ChromeState, TabLayout};
    use crate::command::Command;
    use crate::site::SiteView;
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

    pub(crate) fn site(hidden: usize) -> SiteView {
        SiteView {
            host: "news.test".into(),
            blocked: 0,
            shield_enabled: true,
            shield_on_site: true,
            dark: false,
            web_dark: false,
            dark_override: None,
            unlock: false,
            css: String::new(),
            lists: "EasyList".into(),
            logins: 0,
            hidden,
            font: "original".into(),
            hue: 0,
        }
    }

    fn commands(shots: &[crate::chrome::tests::Shot]) -> Vec<Command> {
        shots
            .iter()
            .flat_map(|s| s.actions.iter())
            .filter_map(|a| match a {
                Action::Command(c) => Some(c.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn zap_banner_shows_while_picking_and_ends() {
        for (layout, expanded) in layouts() {
            let mut st = state(layout, expanded);
            let shots = frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &|_| {});
            assert!(shots[1].visible("끝내기").is_none(), "고르지 않을 때는 배너가 없다");
            let zap = |f: &mut crate::chrome::Frame<'_>| f.zapping = true;
            let shots = frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &zap);
            let last = shots.last().expect("한 장");
            let end = last.visible("끝내기").expect("끝내기 버튼");
            assert!(last.visible("숨길 부분을 누르세요 · Esc로 끝내기").is_some(), "{layout:?} {expanded}");
            assert!(last.content.contains_rect(end), "{layout:?} {expanded}: 페이지 위");
            assert!(last.covers.iter().any(|c| c.contains(end.center())), "배너는 덮개 (페이지로 클릭이 가지 않게)");
            let shots = frames_tweak(SIZE, &mut st, None, None, None, None, click_at(end.center()), &zap);
            assert!(commands(&shots).contains(&Command::ZapEnd), "{layout:?} {expanded}");
        }
    }

    #[test]
    fn site_panel_starts_picking_and_unhides() {
        let mut st = state(TabLayout::Vertical, true);
        st.site_panel = true;
        st.site_anchor = Rect::from_min_size(pos2(200.0, 60.0), egui::vec2(38.0, 28.0));
        let s0 = site(0);
        let shots =
            frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &|f| f.site = Some(s0.clone()));
        let last = shots.last().expect("한 장");
        assert!(last.visible("모두 보이기").is_none(), "숨긴 것이 없으면 없다");
        let pick = last.visible("고르기").expect("고르기 버튼");
        let shots = frames_tweak(SIZE, &mut st, None, None, None, None, click_at(pick.center()), &|f| {
            f.site = Some(s0.clone())
        });
        assert!(commands(&shots).contains(&Command::ZapStart));

        let mut st = state(TabLayout::Vertical, true);
        st.site_panel = true;
        st.site_anchor = Rect::from_min_size(pos2(200.0, 60.0), egui::vec2(38.0, 28.0));
        let s3 = site(3);
        let shots =
            frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &|f| f.site = Some(s3.clone()));
        let last = shots.last().expect("한 장");
        assert!(last.visible("숨긴 요소 3개").is_some());
        let all = last.visible("모두 보이기").expect("모두 보이기");
        let card = last.covers.iter().find(|c| c.contains(all.center())).copied().expect("패널");
        assert!(Rect::from_min_size(pos2(0.0, 0.0), SIZE).contains_rect(card));
        let shots =
            frames_tweak(SIZE, &mut st, None, None, None, None, click_at(all.center()), &|f| f.site = Some(s3.clone()));
        assert!(commands(&shots).contains(&Command::UnhideAll));
    }

    #[test]
    fn site_panel_sets_font_and_hue() {
        let mut st = state(TabLayout::Vertical, true);
        st.site_panel = true;
        st.site_anchor = Rect::from_min_size(pos2(200.0, 60.0), egui::vec2(38.0, 28.0));
        let mut s = site(0);
        s.font = "serif".into();
        let shots = frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &|f| f.site = Some(s.clone()));
        let last = shots.last().expect("한 장");
        for chip in ["원래", "고딕", "명조", "고정폭"] {
            assert!(last.visible(chip).is_some(), "{chip}");
        }
        let label = last.visible("페이지 색").expect("색 줄");
        let card = last.covers.iter().find(|c| c.contains(label.center())).copied().expect("패널");
        assert!(Rect::from_min_size(pos2(0.0, 0.0), SIZE).contains_rect(card), "{card:?}");
        let sw = crate::site::hue_swatches(card, label.min.y - 2.0);
        assert_eq!(sw.len(), 7);
        assert_eq!(sw[0].0, 0, "첫 견본은 원래 색");
        for (_, r) in &sw {
            assert!(card.contains_rect(*r), "견본이 패널 안 {r:?}");
        }

        let gothic = last.visible("고딕").expect("고딕");
        let shots = frames_tweak(SIZE, &mut st, None, None, None, None, click_at(gothic.center()), &|f| {
            f.site = Some(s.clone())
        });
        assert!(commands(&shots).contains(&Command::SetSiteFont("sans".into())));

        let mut st = state(TabLayout::Vertical, true);
        st.site_panel = true;
        st.site_anchor = Rect::from_min_size(pos2(200.0, 60.0), egui::vec2(38.0, 28.0));
        let (hue, r) = sw[3];
        let shots =
            frames_tweak(SIZE, &mut st, None, None, None, None, click_at(r.center()), &|f| f.site = Some(s.clone()));
        assert!(hue > 0);
        assert!(commands(&shots).contains(&Command::SetSiteHue(hue)));
    }
}
