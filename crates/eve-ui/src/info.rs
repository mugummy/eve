//! 알림 카드 (오른쪽 아래): 업데이트 알림, Eve 정보, 오류 같은 짧은 안내. 버튼 몇 개와 닫기

use egui::{Align2, FontId, Id, Rect, Sense, Ui, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::chrome::Action;
use crate::command::Command;
use crate::icons::{self, Icon};
use crate::tokens::radius;

#[derive(Clone, Debug, PartialEq)]
pub struct InfoButton {
    pub label: String,
    pub command: Command,
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InfoCard {
    pub title: String,
    pub body: String,
    pub buttons: Vec<InfoButton>,
    /// 진행 중 (받는 중 등): 버튼 대신 도는 표시
    pub busy: bool,
}

/// 카드를 그리고 그 자리를 돌려준다 (페이지로 마우스가 가지 않게)
pub(crate) fn draw(ui: &mut Ui, lk: &Look, area: Rect, c: &InfoCard, out: &mut Vec<Action>) -> Rect {
    let w = 340.0f32.min(area.width() - 24.0);
    let body_g = ui.painter().layout(c.body.clone(), FontId::proportional(12.0), lk.text_dim, w - 32.0);
    let has_buttons = !c.buttons.is_empty() || c.busy;
    let h = 46.0 + body_g.size().y + if has_buttons { 48.0 } else { 14.0 };
    let card = Rect::from_min_size(pos2(area.max.x - w - 12.0, area.max.y - h - 12.0), vec2(w, h));
    let p = ui.painter().clone();
    lk.card(&p, card, radius::FLOAT, Depth::Float);
    let _ = ui.interact(card, Id::unique("eve-info-card"), Sense::click());
    icons::paint(&p, Rect::from_min_size(card.min + vec2(16.0, 15.0), vec2(16.0, 16.0)), Icon::Sparkle, lk.accent);
    let tr = Rect::from_min_max(card.min + vec2(40.0, 13.0), pos2(card.max.x - 40.0, card.min.y + 34.0));
    p.with_clip_rect(tr).text(tr.min, Align2::LEFT_TOP, &c.title, FontId::proportional(13.5), lk.text);
    let close = Rect::from_min_size(pos2(card.max.x - 34.0, card.min.y + 9.0), vec2(26.0, 26.0));
    let cr = ui.interact(close, Id::unique("eve-info-close"), Sense::click());
    if cr.hovered() {
        p.rect_filled(close, 13.0_f32, lk.hover);
    }
    icons::paint(&p, close.shrink(7.0), Icon::Close, lk.text_dim);
    if cr.on_hover_text("닫기").clicked() {
        out.push(Action::Command(Command::InfoClose));
    }
    p.galley(card.min + vec2(16.0, 40.0), body_g, lk.text_dim);
    let by = card.max.y - 42.0;
    if c.busy {
        egui::Spinner::new()
            .size(16.0)
            .color(lk.text_faint)
            .paint_at(ui, Rect::from_center_size(pos2(card.max.x - 28.0, by + 15.0), vec2(16.0, 16.0)));
    } else {
        let mut x = card.max.x - 12.0;
        for (i, b) in c.buttons.iter().enumerate() {
            let g = p.layout_no_wrap(b.label.clone(), FontId::proportional(12.0), lk.text);
            let r = Rect::from_min_size(pos2(x - g.size().x - 24.0, by), vec2(g.size().x + 24.0, 28.0));
            if r.min.x < card.min.x + 8.0 {
                break;
            }
            let resp = ui.interact(r, Id::unique(("eve-info-btn", i)), Sense::click());
            let fill = if b.primary {
                if resp.hovered() { lk.accent.gamma_multiply(0.88) } else { lk.accent }
            } else if resp.hovered() {
                lk.selected
            } else {
                lk.hover
            };
            p.rect_filled(r, 14.0_f32, fill);
            p.galley(
                pos2(r.min.x + 12.0, r.center().y - g.size().y / 2.0),
                g,
                if b.primary { lk.on_accent } else { lk.text },
            );
            if resp.clicked() {
                out.push(Action::Command(b.command.clone()));
            }
            x = r.min.x - 8.0;
        }
    }
    card
}
