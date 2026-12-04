//! 옆 패널 (`docs/design.md` 20): 페이지 오른쪽 패널 하나에 AI·메모·고정한 웹 패널을 칩으로 바꿔 본다.
//!
//! ```text
//! ┌──────────────────────────────────┐
//! │ [✦][▤][G][N][+]              [×] │  칩 줄 44
//! ├──────────────────────────────────┤
//! │  고른 칩의 내용 (AI·메모·웹 페이지) │
//! └──────────────────────────────────┘
//! ```
//! 패널을 닫으면 아무 자리도 차지하지 않는다 (늘 보이는 아이콘 줄은 두지 않는다).

use egui::{Align2, Color32, Id, Rect, Sense, Ui, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::chrome::{Action, Frame};
use crate::command::Command;
use crate::icons::{self, Icon};
use crate::tokens::{lerp, motion, radius};

/// 옆 패널에 보이는 것
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidePane {
    #[default]
    Ai,
    Notes,
    /// 고정한 웹 패널 n번
    Web(usize),
}

/// 고정한 웹 패널 (앱이 채운다)
#[derive(Clone, Debug, PartialEq)]
pub struct WebPanelView {
    pub title: String,
    pub url: String,
}

/// 웹 패널은 이만큼까지 (칩 줄 한 줄에 들어가게)
pub const MAX_WEB_PANELS: usize = 6;
/// 칩 줄 높이
pub const CHIPS_H: f32 = 44.0;
const CHIP: f32 = 32.0;
const CHIP_GAP: f32 = 2.0;
const PAD: f32 = 8.0;

/// 칩 줄의 자리: (AI, 메모, 웹 패널들, +), 닫기. 폭이 모자라면 뒤의 칩은 빠진다 (팔레트로는 열 수 있다)
pub(crate) struct Chips {
    pub ai: Rect,
    pub notes: Rect,
    pub web: Vec<Rect>,
    pub plus: Option<Rect>,
    pub close: Rect,
}

pub(crate) fn chips(panel: Rect, n_web: usize) -> Chips {
    let y = panel.min.y + (CHIPS_H - CHIP) / 2.0;
    let close = Rect::from_min_size(pos2(panel.max.x - PAD - CHIP, y), vec2(CHIP, CHIP));
    let limit = close.min.x - CHIP_GAP;
    let at =
        |k: usize| Rect::from_min_size(pos2(panel.min.x + PAD + k as f32 * (CHIP + CHIP_GAP), y), vec2(CHIP, CHIP));
    let fits = |r: &Rect| r.max.x <= limit;
    let web: Vec<Rect> = (0..n_web).map(|k| at(2 + k)).take_while(fits).collect();
    let plus = Some(at(2 + n_web)).filter(|r| n_web < MAX_WEB_PANELS && fits(r));
    Chips { ai: at(0), notes: at(1), web, plus, close }
}

/// 옆 패널: 카드·칩 줄을 그리고 내용 자리(몸통)를 돌려준다
pub(crate) fn panel(ui: &mut Ui, lk: &Look, pane: SidePane, f: &Frame, rect: Rect, out: &mut Vec<Action>) -> Rect {
    let p = ui.painter().clone();
    lk.card(&p, rect, radius::panel(), Depth::Panel);
    let _ = ui.interact(rect, Id::unique("eve-side-panel"), Sense::click());
    let c = chips(rect, f.web_panels.len());
    let key = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
    if chip(ui, lk, c.ai, ChipFace::Icon(Icon::Sparkle), pane == SidePane::Ai, &format!("AI 도우미 ({key}J)"), "ai")
        .clicked()
    {
        out.push(Action::Command(Command::ShowSide(SidePane::Ai)));
    }
    let notes_tip = format!("메모 ({key}Shift+M)");
    if chip(ui, lk, c.notes, ChipFace::Icon(Icon::Note), pane == SidePane::Notes, &notes_tip, "notes").clicked() {
        out.push(Action::Command(Command::ShowSide(SidePane::Notes)));
    }
    for (k, r) in c.web.iter().enumerate() {
        let w = &f.web_panels[k];
        let name = label(w);
        let resp = chip(ui, lk, *r, ChipFace::Letter(&name), pane == SidePane::Web(k), &name, &format!("web{k}"));
        if resp.clicked() {
            out.push(Action::Command(Command::ShowSide(SidePane::Web(k))));
        }
        resp.context_menu(|ui| {
            if ui.button("옆 패널에서 빼기").clicked() {
                out.push(Action::Command(Command::UnpinWebPanel(k)));
                ui.close();
            }
        });
    }
    if let Some(r) = c.plus
        && chip(ui, lk, r, ChipFace::Icon(Icon::Plus), false, "이 사이트를 옆 패널에", "plus").clicked()
    {
        out.push(Action::Command(Command::PinWebPanel));
    }
    if chip(ui, lk, c.close, ChipFace::Icon(Icon::Close), false, "옆 패널 닫기", "close").clicked() {
        out.push(Action::Command(Command::CloseSide));
    }
    // 칩 줄 아래 가는 선
    let y = rect.min.y + CHIPS_H;
    p.line_segment(
        [pos2(rect.min.x + PAD, y), pos2(rect.max.x - PAD, y)],
        egui::Stroke::new(1.0_f32, lk.text_faint.gamma_multiply(0.25)),
    );
    Rect::from_min_max(pos2(rect.min.x, y + 1.0), rect.max)
}

/// 웹 패널 도구 줄 높이
const TOOLS_H: f32 = 36.0;

/// 웹 패널 칸: 위에 도구 줄(뒤로·새로 고침·탭으로 열기), 아래 페이지 자리.
/// 페이지 그림은 앱이 넣는다: 그 자리를 그리기 순서 안에 잡아 두고(`ShapeIdx`) 돌려준다
pub(crate) fn web_body(
    ui: &mut Ui,
    lk: &Look,
    body: Rect,
    out: &mut Vec<Action>,
) -> (Rect, Rect, egui::layers::ShapeIdx) {
    let tools = Rect::from_min_size(body.min + vec2(PAD, 4.0), vec2(body.width() - 2.0 * PAD, TOOLS_H - 8.0));
    let mut x = tools.min.x;
    for (icon, label, cmd) in
        [(Icon::Back, "뒤로", Command::SideBack), (Icon::Reload, "새로 고침", Command::SideReload)]
    {
        let w = tool(ui, lk, pos2(x, tools.min.y), Some(icon), label, &mut || out.push(Action::Command(cmd.clone())));
        x += w + 4.0;
    }
    let tab_w = text_w(ui, "탭으로 열기") + 20.0;
    tool(ui, lk, pos2(tools.max.x - tab_w, tools.min.y), None, "탭으로 열기", &mut || {
        out.push(Action::Command(Command::SideToTab))
    });
    let page = Rect::from_min_max(pos2(body.min.x + 6.0, body.min.y + TOOLS_H), body.max - vec2(6.0, 6.0));
    // 페이지가 오기 전에는 옅은 바탕 (앱이 이 자리를 페이지로 바꾼다)
    let idx = ui.painter().add(egui::Shape::rect_filled(page, radius::control(), lk.hover));
    (Rect::from_min_max(body.min, pos2(body.max.x, page.min.y)), page, idx)
}

fn text_w(ui: &Ui, label: &str) -> f32 {
    ui.painter().layout_no_wrap(label.into(), crate::tokens::font(12.0), Color32::WHITE).size().x
}

/// 도구 줄 단추 (아이콘 + 글). 폭을 돌려준다
fn tool(ui: &mut Ui, lk: &Look, at: egui::Pos2, icon: Option<Icon>, label: &str, on: &mut dyn FnMut()) -> f32 {
    let w = text_w(ui, label) + if icon.is_some() { 34.0 } else { 20.0 };
    let r = Rect::from_min_size(at, vec2(w, TOOLS_H - 8.0));
    let id = Id::unique(("eve-side-tool", label));
    let resp = ui.interact(r, id, Sense::click());
    let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), motion::color());
    let p = ui.painter();
    p.rect_filled(r, radius::control(), lerp(Color32::TRANSPARENT, lk.hover, h));
    let color = lerp(lk.text_dim, lk.text, h);
    let mut tx = r.min.x + 10.0;
    if let Some(icon) = icon {
        icons::paint(p, Rect::from_center_size(pos2(r.min.x + 17.0, r.center().y), vec2(14.0, 14.0)), icon, color);
        tx = r.min.x + 28.0;
    }
    p.text(pos2(tx, r.center().y), Align2::LEFT_CENTER, label, crate::tokens::font(12.0), color);
    if resp.clicked() {
        on();
    }
    w
}

/// 칩에 보일 이름: 제목, 없으면 사이트 이름
pub(crate) fn label(w: &WebPanelView) -> String {
    if !w.title.trim().is_empty() { w.title.trim().to_string() } else { crate::chrome::short_url(&w.url) }
}

enum ChipFace<'a> {
    Icon(Icon),
    Letter(&'a str),
}

fn chip(ui: &mut Ui, lk: &Look, r: Rect, face: ChipFace, on: bool, tip: &str, key: &str) -> egui::Response {
    let id = Id::unique(("eve-side-chip", key));
    let resp = ui.interact(r, id, Sense::click());
    let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), motion::color());
    let t = ui.ctx().animate_bool_with_time(id.with("on"), on, motion::short());
    let p = ui.painter();
    p.rect_filled(
        r,
        radius::control(),
        lerp(lerp(Color32::TRANSPARENT, lk.hover, h), lk.accent.gamma_multiply(0.22), t),
    );
    let color = lerp(lerp(lk.text_dim, lk.text, h), lk.accent, t);
    match face {
        ChipFace::Icon(icon) => icons::paint(p, Rect::from_center_size(r.center(), vec2(16.0, 16.0)), icon, color),
        ChipFace::Letter(name) => {
            let first: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            p.circle_stroke(r.center(), 9.5, egui::Stroke::new(1.2_f32, color));
            p.text(r.center(), Align2::CENTER_CENTER, first, crate::tokens::font(11.0), color);
        }
    }
    resp.on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_fit_in_one_row() {
        let panel = Rect::from_min_size(pos2(0.0, 0.0), vec2(372.0, 600.0));
        let c = chips(panel, MAX_WEB_PANELS);
        assert_eq!(c.web.len(), MAX_WEB_PANELS, "웹 패널을 가득 채워도 한 줄에");
        assert!(c.plus.is_none(), "가득 차면 + 없음");
        assert!(c.web.last().unwrap().max.x < c.close.min.x);
        let c = chips(panel, 2);
        assert!(c.plus.is_some_and(|p| p.min.x > c.web[1].max.x));
        // 좁은 패널: 들어가지 않는 칩은 빠지고 닫기와 겹치지 않는다
        let c = chips(Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 600.0)), 6);
        assert!(c.web.len() < 6);
        assert!(c.web.iter().chain(c.plus.iter()).all(|r| r.max.x < c.close.min.x));
    }
}
