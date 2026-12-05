//! 멈춘 탭 안내 (`docs/design.md` 23): 페이지를 그리던 프로세스가 죽으면 마지막 화면 대신 안내 카드와 "다시 불러오기".

use egui::{Align2, Color32, Id, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use crate::backdrop::Look;
use crate::chrome::Action;
use crate::command::Command;
use crate::icons::{self, Icon};
use crate::tokens::{font, radius};

const CARD_W: f32 = 440.0;

/// 페이지 자리 전체를 덮는 안내. 덮은 자리를 돌려준다. `keys`면 Enter로 다시 불러온다
pub(crate) fn card(ui: &mut Ui, lk: &Look, content: Rect, keys: bool, out: &mut Vec<Action>) -> Rect {
    let p = ui.painter().clone();
    p.rect_filled(content, radius::panel(), lk.pal.bg);
    let _ = ui.interact(content, Id::unique("eve-crashed-cover"), Sense::click());
    let w = CARD_W.min(content.width() - 32.0);
    let body = "페이지를 그리던 프로그램이 멈췄습니다. 다시 불러오면 이어서 볼 수 있습니다.";
    let galley = p.layout(body.into(), font(14.0), lk.text_dim, w - 64.0);
    let body_h = galley.size().y;
    // 위 여백 32 + 아이콘 52 + 제목 38 + 본문 + 24 + 단추 40 + 아래 여백 32
    let h = 32.0 + 52.0 + 38.0 + body_h + 24.0 + 40.0 + 32.0;
    let card = Rect::from_center_size(content.center(), vec2(w, h));
    p.rect_filled(card, radius::panel(), lk.pal.float);
    let x = card.min.x + 32.0;
    let mut y = card.min.y + 32.0;
    icons::paint(&p, Rect::from_min_size(pos2(x, y), vec2(32.0, 32.0)), Icon::Reload, lk.text_dim);
    y += 52.0;
    p.text(pos2(x, y), Align2::LEFT_TOP, "이 탭이 멈췄습니다", font(22.0), lk.text);
    y += 38.0;
    p.galley(pos2(x, y), galley, lk.text_dim);
    y += body_h + 24.0;
    let label = "다시 불러오기";
    let bw = ui.painter().layout_no_wrap(label.into(), font(14.0), Color32::WHITE).size().x + 40.0;
    let b = Rect::from_min_size(pos2(x, y), vec2(bw, 40.0));
    let resp = ui.interact(b, Id::unique("eve-crashed-reload"), Sense::click());
    let fill = if resp.hovered() { lk.accent.gamma_multiply(0.88) } else { lk.accent };
    p.rect_filled(b, 20.0_f32, fill);
    p.text(b.center(), Align2::CENTER_CENTER, label, font(14.0), lk.pal.on_accent);
    let key = keys && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    if resp.on_hover_text("Enter · Ctrl+R").clicked() || key {
        out.push(Action::Command(Command::ReloadCrashed));
    }
    content
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn crashed_tab_shows_a_card_that_reloads_by_click_and_enter() {
        let set = |f: &mut crate::chrome::Frame<'_>| f.crashed = true;
        let mut st = ChromeState::default();
        let shots = frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &set);
        let last = shots.last().unwrap();
        assert!(last.visible("이 탭이 멈췄습니다").is_some());
        let again = last.visible("다시 불러오기").expect("다시 불러오기 단추");
        assert!(last.content.contains_rect(again));
        assert!(last.covers.iter().any(|c| c.contains_rect(last.content)), "멈춘 화면 전체를 덮는다");
        let shots = frames_tweak(SIZE, &mut st, None, None, None, None, click_at(again.center()), &set);
        assert!(commands(&shots).contains(&Command::ReloadCrashed));
        let press = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let shots =
            frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![press(true)], vec![press(false)]], &set);
        assert!(commands(&shots).contains(&Command::ReloadCrashed), "Enter");
        // 멈추지 않은 탭에는 없다
        let shots = frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &|_| {});
        assert!(shots.last().unwrap().visible("이 탭이 멈췄습니다").is_none());
    }
}
