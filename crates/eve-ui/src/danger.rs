//! 위험한 사이트 경고 (`docs/design.md` 22): 공개 악성·피싱 목록에 있는 사이트로 가려 하면 페이지 자리에 경고 카드.

use egui::{Align2, Color32, Id, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::backdrop::Look;
use crate::chrome::Action;
use crate::command::Command;
use crate::icons::{self, Icon};
use crate::tokens::{font, radius};

/// 경고 카드에 그릴 것 (앱이 채운다)
#[derive(Clone, Debug, PartialEq)]
pub struct DangerView {
    pub host: String,
    pub url: String,
    /// 피싱 목록에 있다 (아니면 악성 코드 목록)
    pub phishing: bool,
}

/// 경고 빨강 (밝은·어두운 바탕 둘 다에서 읽힌다)
const RED: Color32 = Color32::from_rgb(0xE5, 0x48, 0x4D);
const CARD_W: f32 = 520.0;

/// 페이지 자리 전체를 덮는 경고. 덮은 자리를 돌려준다. `keys`면 Enter·Esc를 받는다 (팔레트·설정 창이 없을 때)
pub(crate) fn card(ui: &mut Ui, lk: &Look, content: Rect, v: &DangerView, keys: bool, out: &mut Vec<Action>) -> Rect {
    let p = ui.painter().clone();
    p.rect_filled(content, radius::panel(), lk.pal.bg);
    let _ = ui.interact(content, Id::unique("eve-danger-cover"), Sense::click());
    let w = CARD_W.min(content.width() - 32.0);
    let card = Rect::from_center_size(content.center(), vec2(w, 340.0));
    p.rect_filled(card, radius::panel(), lk.pal.float);
    p.rect_stroke(card, radius::panel(), Stroke::new(1.0_f32, RED.gamma_multiply(0.5)), StrokeKind::Inside);
    let x = card.min.x + 32.0;
    let mut y = card.min.y + 32.0;
    icons::paint(&p, Rect::from_min_size(pos2(x, y), vec2(36.0, 36.0)), Icon::Shield, RED);
    y += 52.0;
    p.text(pos2(x, y), Align2::LEFT_TOP, "위험한 사이트입니다", font(22.0), lk.text);
    y += 38.0;
    let body = if v.phishing {
        "비밀번호·카드 번호를 훔치려는 사이트로 알려져 있습니다."
    } else {
        "컴퓨터에 해로운 프로그램을 퍼뜨리는 사이트로 알려져 있습니다."
    };
    let galley = p.layout(body.into(), font(14.0), lk.text_dim, w - 64.0);
    let h = galley.size().y;
    p.galley(pos2(x, y), galley, lk.text_dim);
    y += h + 10.0;
    p.text(pos2(x, y), Align2::LEFT_TOP, v.host.as_str(), font(13.0), RED);
    y += 34.0;
    // 강조 단추: 돌아가기 (Enter·Esc)
    let back_w = text_w(ui, "안전한 곳으로 돌아가기", 14.0) + 40.0;
    let back = Rect::from_min_size(pos2(x, y), vec2(back_w, 40.0));
    let resp = ui.interact(back, Id::unique("eve-danger-back"), Sense::click());
    let fill = if resp.hovered() { lk.accent.gamma_multiply(0.88) } else { lk.accent };
    p.rect_filled(back, 20.0_f32, fill);
    p.text(back.center(), Align2::CENTER_CENTER, "안전한 곳으로 돌아가기", font(14.0), lk.pal.on_accent);
    let key = keys
        && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Escape));
    if resp.on_hover_text("Enter · Esc").clicked() || key {
        out.push(Action::Command(Command::DangerBack));
    }
    // 작은 글 단추: 계속
    let go_w = text_w(ui, "위험을 알고 계속", 12.5) + 8.0;
    let go = Rect::from_min_size(pos2(back.max.x + 16.0, back.center().y - 10.0), vec2(go_w, 20.0));
    let resp = ui.interact(go, Id::unique("eve-danger-go"), Sense::click());
    let color = if resp.hovered() { lk.text } else { lk.text_faint };
    p.text(go.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, "위험을 알고 계속", font(12.5), color);
    if resp.hovered() {
        p.line_segment([pos2(go.min.x + 4.0, go.max.y), pos2(go.max.x - 4.0, go.max.y)], Stroke::new(1.0_f32, color));
    }
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        out.push(Action::Command(Command::DangerProceed));
    }
    p.text(
        pos2(x, card.max.y - 28.0),
        Align2::LEFT_CENTER,
        "공개 목록(malware-filter)으로 이 컴퓨터에서 확인했습니다",
        font(11.5),
        lk.text_faint,
    );
    content
}

fn text_w(ui: &Ui, s: &str, size: f32) -> f32 {
    ui.painter().layout_no_wrap(s.into(), font(size), Color32::WHITE).size().x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::tests::{click_at, frames_tweak};
    use crate::chrome::{Action, ChromeState};
    use crate::command::Command;

    const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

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

    fn view(phishing: bool) -> &'static DangerView {
        Box::leak(Box::new(DangerView {
            host: "login-bank.test".into(),
            url: "https://login-bank.test/x".into(),
            phishing,
        }))
    }

    #[test]
    fn card_covers_the_page_and_offers_back_and_proceed() {
        let v = view(true);
        let set = move |f: &mut crate::chrome::Frame<'_>| f.danger = Some(v);
        let mut st = ChromeState::default();
        let shots = frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &set);
        let last = shots.last().unwrap();
        assert!(last.visible("위험한 사이트입니다").is_some());
        assert!(last.visible("login-bank.test").is_some(), "호스트");
        assert!(last.texts.iter().any(|(t, ..)| t.contains("비밀번호")), "피싱 문구");
        let back = last.visible("안전한 곳으로 돌아가기").expect("돌아가기");
        let go = last.visible("위험을 알고 계속").expect("계속");
        assert!(last.covers.iter().any(|c| c.contains_rect(last.content)), "페이지 전체를 덮는다");
        let shots = frames_tweak(SIZE, &mut st, None, None, None, None, click_at(back.center()), &set);
        assert!(commands(&shots).contains(&Command::DangerBack));
        let shots = frames_tweak(SIZE, &mut st, None, None, None, None, click_at(go.center()), &set);
        assert!(commands(&shots).contains(&Command::DangerProceed));
    }

    #[test]
    fn malware_wording_and_keys_go_back() {
        let v = view(false);
        let set = move |f: &mut crate::chrome::Frame<'_>| f.danger = Some(v);
        let mut st = ChromeState::default();
        let shots = frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &set);
        assert!(shots.last().unwrap().texts.iter().any(|(t, ..)| t.contains("해로운 프로그램")), "악성 문구");
        for key in [egui::Key::Enter, egui::Key::Escape] {
            let press = |pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            };
            let shots = frames_tweak(
                SIZE,
                &mut st,
                None,
                None,
                None,
                None,
                vec![vec![], vec![press(true)], vec![press(false)]],
                &set,
            );
            assert!(commands(&shots).contains(&Command::DangerBack), "{key:?}");
        }
    }
}
