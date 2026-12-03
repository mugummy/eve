//! 확장 버튼과 패널 (브라우저 전체 확장).
//!
//! - 버튼(퍼즐): 버튼·패널을 선언한 켜진 확장이 하나라도 있을 때만, 다운로드 버튼 옆에 보인다
//! - 패널: 버튼에 붙는 카드. 확장이 여럿이면 목록 → 하나를 누르면 그 확장의 패널, 하나면 바로 그 패널
//! - 확장은 화면을 직접 그리지 못한다: 선언한 노드(글·버튼·토글·입력·항목)를 Eve 부품으로 그린다

use egui::{
    Align, Align2, Color32, CornerRadius, Id, Layout, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};

use crate::backdrop::{Depth, Look};
use crate::chrome::{Action, ChromeState};
use crate::command::Command;
use crate::icons;
pub use crate::icons::Icon;
use crate::tokens::{lerp, motion, radius};

const PANEL_W: f32 = 320.0;
const PANEL_MAX_H: f32 = 420.0;
const HEAD_H: f32 = 44.0;
const PAD: f32 = 12.0;

/// 확장 패널의 한 줄
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtNodeView {
    Text(String),
    Button { id: String, label: String },
    Toggle { id: String, label: String, on: bool },
    Input { id: String, placeholder: String, value: String },
    Item { id: String, label: String, detail: String },
}

/// 버튼·패널을 선언한 확장 하나
#[derive(Clone, Debug, PartialEq)]
pub struct ExtEntryView {
    pub ext: String,
    /// 확장 이름
    pub name: String,
    /// 버튼 이름 (확장이 정한 것, 없으면 확장 이름)
    pub title: String,
    pub icon: Icon,
    pub panel: Vec<ExtNodeView>,
}

/// 앱이 채워 주는 확장 UI
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtBarView {
    pub entries: Vec<ExtEntryView>,
    /// 팔레트 명령 (확장 id, 명령 id, "확장 이름: 명령")
    pub commands: Vec<(String, String, String)>,
}

/// 확장이 고른 아이콘 이름 → 아이콘 (모르는 이름은 퍼즐)
pub fn icon_of(name: &str) -> Icon {
    match name {
        "star" => Icon::Star,
        "bolt" => Icon::Bolt,
        "list" => Icon::List,
        "clock" => Icon::Clock,
        "note" => Icon::Note,
        "tabs" => Icon::Spaces,
        "moon" => Icon::Moon,
        "search" => Icon::Search,
        _ => Icon::Puzzle,
    }
}

/// 확장 버튼 (퍼즐). 눌렸으면 true
pub(crate) fn button(ui: &mut Ui, lk: &Look, r: Rect, open: bool) -> bool {
    let id = Id::unique(("eve-ext-toggle", r.min.x as i32, r.min.y as i32));
    let resp = ui.interact(r, id, Sense::click());
    let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), motion::color());
    let t = ui.ctx().animate_bool_with_time(id.with("on"), open, motion::short());
    let p = ui.painter();
    p.rect_filled(
        r,
        radius::control(),
        lerp(lerp(Color32::TRANSPARENT, lk.hover, h), lk.accent.gamma_multiply(0.22), t),
    );
    let color = if open { lk.accent } else { lerp(lk.text_dim, lk.text, h) };
    icons::paint(p, Rect::from_center_size(r.center(), vec2(16.0, 16.0)), Icon::Puzzle, color);
    resp.on_hover_text("확장").clicked()
}

/// 버튼을 눌렀을 때: 패널을 열고 닫는다. 확장이 하나면 바로 그 확장을 연다
pub(crate) fn toggle(st: &mut ChromeState, v: &ExtBarView, out: &mut Vec<Action>) {
    st.ext_panel = !st.ext_panel;
    if st.ext_panel {
        st.ext_open = None;
        if let [only] = v.entries.as_slice() {
            st.ext_open = Some(only.ext.clone());
            out.push(Action::Command(Command::ExtButton(only.ext.clone())));
        }
    }
}

/// 노드 하나의 높이
fn node_h(ui: &Ui, lk: &Look, n: &ExtNodeView, w: f32) -> f32 {
    match n {
        ExtNodeView::Text(t) => {
            let g = ui.painter().layout(t.clone(), crate::tokens::font(13.0), lk.text_dim, w);
            g.size().y + 10.0
        }
        ExtNodeView::Button { .. } | ExtNodeView::Toggle { .. } => 40.0,
        ExtNodeView::Input { .. } => 44.0,
        ExtNodeView::Item { detail, .. } => {
            if detail.is_empty() {
                36.0
            } else {
                48.0
            }
        }
    }
}

/// 확장 패널. 열려 있으면 카드 자리, 닫기를 누르면 None
pub(crate) fn panel(
    ui: &mut Ui,
    lk: &Look,
    st: &mut ChromeState,
    v: &ExtBarView,
    out: &mut Vec<Action>,
) -> Option<Rect> {
    // 보던 확장이 사라졌으면 목록으로
    if st.ext_open.as_ref().is_some_and(|id| !v.entries.iter().any(|e| &e.ext == id)) {
        st.ext_open = None;
    }
    if st.ext_open.is_none()
        && let [only] = v.entries.as_slice()
    {
        st.ext_open = Some(only.ext.clone());
    }
    let open = st.ext_open.clone().and_then(|id| v.entries.iter().find(|e| e.ext == id).cloned());
    let screen = lk.screen;
    let w = PANEL_W.min(screen.width() - 16.0);
    let inner_w = w - 2.0 * PAD;
    let body_h: f32 = match &open {
        Some(e) if e.panel.is_empty() => 48.0,
        Some(e) => e.panel.iter().map(|n| node_h(ui, lk, n, inner_w - 8.0)).sum::<f32>() + 4.0,
        None => v.entries.len() as f32 * 36.0 + 4.0,
    };
    let max_h = PANEL_MAX_H.min(screen.height() - 16.0);
    let h = (HEAD_H + body_h + PAD).min(max_h);
    let card = crate::downloads::place(screen, st.ext_anchor, w, h);
    let p = ui.painter().clone();
    lk.card(&p, card, radius::float(), Depth::Float);
    let _blocker = ui.interact(card, Id::unique("eve-ext-card"), Sense::click());

    // 머리: (← ) 제목, 닫기
    let mut tx = card.min.x + 16.0;
    let many = v.entries.len() > 1;
    if open.is_some() && many {
        let back = Rect::from_min_size(pos2(card.min.x + 8.0, card.min.y + 10.0), vec2(26.0, 26.0));
        let br = ui.interact(back, Id::unique("eve-ext-back"), Sense::click());
        if br.hovered() {
            p.rect_filled(back, 13.0_f32, lk.hover);
        }
        icons::paint(&p, back.shrink(6.0), Icon::Back, lk.text_dim);
        if br.on_hover_text("확장 목록").clicked() {
            st.ext_open = None;
        }
        tx = back.max.x + 6.0;
    }
    let title = open.as_ref().map(|e| e.name.clone()).unwrap_or_else(|| "확장".into());
    let close = Rect::from_min_size(pos2(card.max.x - 36.0, card.min.y + 10.0), vec2(26.0, 26.0));
    p.with_clip_rect(Rect::from_min_max(pos2(tx, card.min.y), pos2(close.min.x - 4.0, card.min.y + HEAD_H))).text(
        pos2(tx, card.min.y + 23.0),
        Align2::LEFT_CENTER,
        title,
        crate::tokens::font(13.0),
        lk.text_dim,
    );
    let cr = ui.interact(close, Id::unique("eve-ext-close"), Sense::click());
    if cr.hovered() {
        p.rect_filled(close, 13.0_f32, lk.hover);
    }
    icons::paint(&p, close.shrink(7.0), Icon::Close, lk.text_dim);
    if cr.on_hover_text("닫기 (Esc)").clicked() {
        return None;
    }

    let area =
        Rect::from_min_max(pos2(card.min.x + PAD, card.min.y + HEAD_H), pos2(card.max.x - PAD, card.max.y - PAD));
    let mut child = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(area);
    let key = open.as_ref().map(|e| e.ext.clone()).unwrap_or_default();
    egui::ScrollArea::vertical().id_salt(("eve-ext-scroll", key)).auto_shrink([false, false]).show(&mut child, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let w = ui.available_width();
        match &open {
            None => {
                for e in &v.entries {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
                    let r = r.shrink2(vec2(0.0, 2.0));
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(r, radius::control(), lk.hover);
                    }
                    icons::paint(
                        p,
                        Rect::from_min_size(pos2(r.min.x + 8.0, r.center().y - 8.0), vec2(16.0, 16.0)),
                        e.icon,
                        lk.accent,
                    );
                    p.with_clip_rect(r).text(
                        pos2(r.min.x + 34.0, r.center().y),
                        Align2::LEFT_CENTER,
                        &e.title,
                        crate::tokens::font(13.0),
                        lk.text,
                    );
                    if resp.on_hover_text(&e.name).clicked() {
                        st.ext_open = Some(e.ext.clone());
                        out.push(Action::Command(Command::ExtButton(e.ext.clone())));
                    }
                }
            }
            Some(e) if e.panel.is_empty() => {
                ui.add_space(14.0);
                ui.label(egui::RichText::new("이 확장은 보여 줄 내용이 없습니다").size(12.5).color(lk.text_faint));
            }
            Some(e) => {
                for (i, n) in e.panel.iter().enumerate() {
                    node(ui, lk, st, &e.ext, i, n, w, out);
                }
            }
        }
    });
    Some(card)
}

#[allow(clippy::too_many_arguments)]
fn node(
    ui: &mut Ui,
    lk: &Look,
    st: &mut ChromeState,
    ext: &str,
    i: usize,
    n: &ExtNodeView,
    w: f32,
    out: &mut Vec<Action>,
) {
    let send = |out: &mut Vec<Action>, id: &str, value: Option<String>| {
        out.push(Action::Command(Command::ExtUi { ext: ext.to_string(), id: id.to_string(), value }))
    };
    let h = node_h(ui, lk, n, w - 8.0);
    match n {
        ExtNodeView::Text(t) => {
            let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            let g = ui.painter().layout(t.clone(), crate::tokens::font(13.0), lk.text_dim, w - 8.0);
            ui.painter().galley(pos2(r.min.x + 4.0, r.min.y + 5.0), g, lk.text_dim);
        }
        ExtNodeView::Button { id, label } => {
            let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
            let b = r.shrink2(vec2(0.0, 4.0));
            let hv =
                ui.ctx().animate_bool_with_time(Id::unique(("eve-ext-btn-h", ext, i)), resp.hovered(), motion::color());
            let p = ui.painter();
            p.rect_filled(b, radius::control(), lerp(lk.selected, lk.hover, hv));
            p.rect_stroke(b, radius::control(), Stroke::new(1.0_f32, lk.edge), StrokeKind::Inside);
            p.with_clip_rect(b).text(b.center(), Align2::CENTER_CENTER, label, crate::tokens::font(13.0), lk.text);
            if resp.clicked() {
                send(out, id, None);
            }
        }
        ExtNodeView::Toggle { id, label, on } => {
            let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(r.shrink2(vec2(0.0, 2.0)), radius::control(), lk.hover);
            }
            let sw = Rect::from_min_size(pos2(r.max.x - 44.0, r.center().y - 10.0), vec2(36.0, 20.0));
            p.with_clip_rect(Rect::from_min_max(r.min, pos2(sw.min.x - 8.0, r.max.y))).text(
                pos2(r.min.x + 8.0, r.center().y),
                Align2::LEFT_CENTER,
                label,
                crate::tokens::font(13.0),
                lk.text,
            );
            let flipped = crate::site::switch(ui, lk, sw, *on, Id::unique(("eve-ext-sw", ext, i)));
            if resp.clicked() || flipped {
                send(out, id, Some((!on).to_string()));
            }
        }
        ExtNodeView::Input { id, placeholder, value } => {
            let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            let field = r.shrink2(vec2(0.0, 5.0));
            let p = ui.painter();
            p.rect_filled(field, radius::control(), lk.hover);
            p.rect_stroke(field, radius::control(), Stroke::new(1.0_f32, lk.edge_strong), StrokeKind::Inside);
            let k = (ext.to_string(), id.clone());
            let mut text = st.ext_inputs.get(&k).cloned().unwrap_or_else(|| value.clone());
            let edit = egui::TextEdit::singleline(&mut text)
                .id(Id::unique(("eve-ext-input", ext, id.as_str())))
                .frame(egui::Frame::NONE)
                .hint_text(egui::RichText::new(placeholder).color(lk.text_faint))
                .font(crate::tokens::font(13.0))
                .text_color(lk.text)
                .desired_width(field.width() - 20.0);
            let resp = ui.put(field.shrink2(vec2(10.0, 6.0)), edit);
            // `put`은 커서를 글칸 아래로 되돌린다: 다음 노드가 칸에 붙지 않게 이 줄 아래로 다시 옮긴다
            ui.advance_cursor_after_rect(r);
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                send(out, id, Some(text.clone()));
                st.ext_inputs.remove(&k);
            } else if text != *value {
                st.ext_inputs.insert(k, text);
            } else {
                st.ext_inputs.remove(&k);
            }
        }
        ExtNodeView::Item { id, label, detail } => {
            let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
            let p = ui.painter();
            let row = r.shrink2(vec2(0.0, 2.0));
            if resp.hovered() {
                p.rect_filled(row, CornerRadius::same(radius::control()), lk.hover);
            }
            let clip = p.with_clip_rect(row.shrink2(vec2(8.0, 0.0)));
            if detail.is_empty() {
                clip.text(
                    pos2(row.min.x + 8.0, row.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    crate::tokens::font(13.0),
                    lk.text,
                );
            } else {
                clip.text(
                    pos2(row.min.x + 8.0, row.min.y + 6.0),
                    Align2::LEFT_TOP,
                    label,
                    crate::tokens::font(13.0),
                    lk.text,
                );
                clip.text(
                    pos2(row.min.x + 8.0, row.min.y + 25.0),
                    Align2::LEFT_TOP,
                    detail,
                    crate::tokens::font(12.0),
                    lk.text_faint,
                );
            }
            if resp.clicked() {
                send(out, id, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::tests::{click_at, frames_ext};
    use crate::chrome::{Action, ChromeState, TabLayout};
    use crate::command::Command;
    use egui::{Rect, pos2, vec2};

    fn entry(ext: &str, panel: Vec<ExtNodeView>) -> ExtEntryView {
        ExtEntryView {
            ext: ext.into(),
            name: format!("{ext} 확장"),
            title: format!("{ext} 열기"),
            icon: Icon::Note,
            panel,
        }
    }

    fn bar(entries: Vec<ExtEntryView>) -> ExtBarView {
        ExtBarView { entries, commands: vec![] }
    }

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
    fn ext_button_shows_only_with_entries() {
        let dl = crate::downloads::tests::shown_view();
        for (layout, expanded) in layouts() {
            let mut st = state(layout, expanded);
            frames_ext(SIZE, &mut st, Some(&dl), None, Some(&bar(vec![])), vec![vec![]; 2]);
            assert_eq!(st.ext_anchor, Rect::NOTHING, "{layout:?} {expanded}: 확장이 없으면 버튼도 없다");
            let mut st = state(layout, expanded);
            frames_ext(SIZE, &mut st, Some(&dl), None, Some(&bar(vec![entry("a", vec![])])), vec![vec![]; 2]);
            let b = st.ext_anchor;
            assert!(b.is_positive(), "{layout:?} {expanded}: 버튼 자리");
            assert!(Rect::from_min_size(pos2(0.0, 0.0), SIZE).contains_rect(b));
            assert!(
                !st.dl_anchor.is_positive() || b.intersect(st.dl_anchor).area() <= 0.0,
                "{layout:?} {expanded}: 다운로드 버튼과 겹침 {b:?} {:?}",
                st.dl_anchor
            );
        }
    }

    #[test]
    fn ext_panel_lists_and_opens_entry() {
        let v = bar(vec![entry("a", vec![ExtNodeView::Text("안녕하세요".into())]), entry("b", vec![])]);
        for (layout, expanded) in layouts() {
            let mut st = state(layout, expanded);
            st.ext_panel = true;
            let shots = frames_ext(SIZE, &mut st, None, None, Some(&v), vec![vec![]; 2]);
            let last = shots.last().unwrap();
            let row = last.visible("a 열기").expect("목록 줄");
            assert!(last.visible("b 열기").is_some());
            let card = last.covers.iter().find(|c| c.contains(row.center())).copied().expect("카드");
            assert!(card.width() <= 320.0 && card.height() <= 420.0);
            assert!(card.distance_to_pos(st.ext_anchor.center()) < 24.0, "{layout:?} {expanded}: 버튼 근처");
            let shots = frames_ext(SIZE, &mut st, None, None, Some(&v), click_at(row.center()));
            assert!(commands(&shots).contains(&Command::ExtButton("a".into())), "{layout:?} {expanded}");
            assert_eq!(st.ext_open.as_deref(), Some("a"));
            assert!(shots.last().unwrap().visible("안녕하세요").is_some());
            assert!(st.ext_panel);
        }
    }

    #[test]
    fn single_entry_opens_its_panel_directly() {
        let v = bar(vec![entry("a", vec![ExtNodeView::Text("바로".into())])]);
        let mut st = state(TabLayout::Vertical, true);
        let b = {
            frames_ext(SIZE, &mut st, None, None, Some(&v), vec![vec![]; 2]);
            st.ext_anchor
        };
        let shots = frames_ext(SIZE, &mut st, None, None, Some(&v), click_at(b.center()));
        assert!(st.ext_panel);
        assert!(commands(&shots).contains(&Command::ExtButton("a".into())));
        assert!(shots.last().unwrap().visible("바로").is_some());
    }

    #[test]
    fn ext_nodes_send_ui_commands() {
        let v = bar(vec![entry(
            "a",
            vec![
                ExtNodeView::Button { id: "go".into(), label: "실행".into() },
                ExtNodeView::Toggle { id: "t".into(), label: "켜기".into(), on: false },
                ExtNodeView::Input { id: "q".into(), placeholder: "검색어".into(), value: String::new() },
                ExtNodeView::Item { id: "i1".into(), label: "항목 하나".into(), detail: "설명".into() },
            ],
        )]);
        let mut st = state(TabLayout::Vertical, true);
        st.ext_panel = true;
        let shots = frames_ext(SIZE, &mut st, None, None, Some(&v), vec![vec![]; 2]);
        let last = shots.last().unwrap();
        let ui_cmd = |id: &str, value: Option<&str>| Command::ExtUi {
            ext: "a".into(),
            id: id.into(),
            value: value.map(str::to_string),
        };
        let btn = last.visible("실행").expect("버튼");
        let tog = last.visible("켜기").expect("토글");
        let item = last.visible("항목 하나").expect("항목");
        assert!(last.visible("설명").is_some());
        let place = last.visible("검색어").expect("입력칸 안내");
        let c = commands(&frames_ext(SIZE, &mut st, None, None, Some(&v), click_at(btn.center())));
        assert!(c.contains(&ui_cmd("go", None)), "{c:?}");
        // 토글은 줄 어디를 눌러도 (오른쪽 스위치 포함)
        let c = commands(&frames_ext(SIZE, &mut st, None, None, Some(&v), click_at(tog.center())));
        assert!(c.contains(&ui_cmd("t", Some("true"))), "{c:?}");
        let c = commands(&frames_ext(SIZE, &mut st, None, None, Some(&v), click_at(item.center())));
        assert!(c.contains(&ui_cmd("i1", None)), "{c:?}");
        // 입력: 누르고 글을 쓰고 Enter
        let mut ev = click_at(place.center());
        ev.push(vec![egui::Event::Text("러스트".into())]);
        ev.push(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]);
        ev.push(vec![]);
        let c = commands(&frames_ext(SIZE, &mut st, None, None, Some(&v), ev));
        assert!(c.contains(&ui_cmd("q", Some("러스트"))), "{c:?}");
    }

    #[test]
    fn ext_panel_scrolls_and_closes() {
        let nodes =
            (0..50).map(|i| ExtNodeView::Item { id: format!("{i}"), label: format!("줄 {i}"), detail: String::new() });
        let v = bar(vec![entry("a", nodes.collect())]);
        let mut st = state(TabLayout::Top, false);
        st.ext_panel = true;
        let shots = frames_ext(SIZE, &mut st, None, None, Some(&v), vec![vec![]; 2]);
        let last = shots.last().unwrap();
        let first = last.visible("줄 0").expect("첫 줄");
        let card = last.covers.iter().find(|c| c.contains(first.center())).copied().expect("카드");
        assert!(card.height() <= 420.0, "{card:?}");
        assert!(last.visible("줄 49").is_none(), "넘치는 줄은 스크롤 안에 숨는다");
        // Esc로 닫힘
        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        frames_ext(SIZE, &mut st, None, None, Some(&v), vec![vec![], vec![esc], vec![]]);
        assert!(!st.ext_panel);
        // 바깥 클릭으로 닫힘
        st.ext_panel = true;
        frames_ext(SIZE, &mut st, None, None, Some(&v), click_at(pos2(640.0, 500.0)));
        assert!(!st.ext_panel);
        // 작은 창에서도 화면 안
        st.ext_panel = true;
        let small = vec2(800.0, 400.0);
        let shots = frames_ext(small, &mut st, None, None, Some(&v), vec![vec![]; 2]);
        let last = shots.last().unwrap();
        let first = last.visible("줄 0").expect("첫 줄");
        let card = last.covers.iter().find(|c| c.contains(first.center())).copied().expect("카드");
        assert!(Rect::from_min_size(pos2(0.0, 0.0), small).contains_rect(card), "{card:?}");
    }

    #[test]
    fn long_text_wraps_inside_card() {
        let long = "가".repeat(200);
        let v = bar(vec![entry("a", vec![ExtNodeView::Text(long)])]);
        let mut st = state(TabLayout::Vertical, true);
        st.ext_panel = true;
        let shots = frames_ext(SIZE, &mut st, None, None, Some(&v), vec![vec![]; 2]);
        let last = shots.last().unwrap();
        let (_, r, _) = last.texts.iter().find(|(t, _, _)| t.starts_with("가가")).expect("글");
        let card = last.covers.iter().find(|c| c.contains(r.min + vec2(1.0, 1.0))).copied().expect("카드");
        assert!(r.max.x <= card.max.x, "글이 카드 밖으로 나감 {r:?} {card:?}");
    }
}
