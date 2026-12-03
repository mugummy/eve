//! AI 번역 카드: 고른 글의 번역을 페이지 위 가운데에 보인다 (사이트 부스트 카드와 같은 자리).

use egui::{Id, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::chrome::Action;
use crate::command::Command;
use crate::icons::{self, Icon};

/// 번역 카드에 보일 것
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranslateView {
    /// AI가 옮기는 중
    Working,
    /// 원문과 번역
    Done {
        source: String,
        text: String,
    },
    Failed(String),
}

/// 번역 글이 이보다 길면 카드 안에서 스크롤한다
const MAX_TEXT_H: f32 = 220.0;

/// 번역 카드 (페이지 위 가운데). 돌려준 자리는 덮개
pub(crate) fn card(ui: &mut Ui, lk: &Look, page: Rect, v: &TranslateView, out: &mut Vec<Action>) -> Rect {
    let p = ui.painter().clone();
    let w = 460.0f32.min(page.width() - 16.0);
    let x = page.center().x - w / 2.0;
    let text_w = w - 32.0;
    let body = match v {
        TranslateView::Done { text, .. } => Some(p.layout(text.clone(), crate::tokens::font(14.0), lk.text, text_w)),
        _ => None,
    };
    let text_h = body.as_ref().map_or(0.0, |g| g.size().y.min(MAX_TEXT_H));
    let h = if body.is_some() { 38.0 + 22.0 + text_h + 12.0 + 36.0 } else { 48.0 };
    let r = Rect::from_min_size(pos2(x, page.min.y + 12.0), vec2(w, h.min(page.height() - 24.0)));
    lk.card(&p, r, 16, Depth::Float);
    let _ = ui.interact(r, Id::unique("eve-tr-card"), Sense::click());
    icons::paint(
        &p,
        Rect::from_min_size(pos2(r.min.x + 14.0, r.min.y + 15.0), vec2(16.0, 16.0)),
        Icon::Sparkle,
        lk.accent,
    );
    let mut right = r.max.x - 10.0;
    let title = match v {
        TranslateView::Working => {
            if crate::site::pill(ui, lk, &mut right, r.min.y + 11.0, "멈추기", false, "tr-stop") {
                out.push(Action::Command(Command::TranslateClose));
            }
            "AI가 번역하는 중…".to_string()
        }
        TranslateView::Failed(msg) => {
            if crate::site::pill(ui, lk, &mut right, r.min.y + 11.0, "닫기", false, "tr-close") {
                out.push(Action::Command(Command::TranslateClose));
            }
            msg.clone()
        }
        TranslateView::Done { .. } => "AI 번역".to_string(),
    };
    let tr = Rect::from_min_max(pos2(r.min.x + 38.0, r.min.y + 8.0), pos2(right - 8.0, r.min.y + 38.0));
    let g = p.layout_no_wrap(title, crate::tokens::font(13.0), lk.text);
    p.with_clip_rect(tr).galley(pos2(tr.min.x, tr.center().y - g.size().y / 2.0), g, lk.text);
    if let (TranslateView::Done { source, text }, Some(g)) = (v, body) {
        // 원문 한 줄 (흐리게, 넘치면 잘린다)
        let sr = Rect::from_min_size(pos2(r.min.x + 16.0, r.min.y + 38.0), vec2(text_w, 18.0));
        let one: String = source.split_whitespace().collect::<Vec<_>>().join(" ");
        let sg = p.layout_no_wrap(one, crate::tokens::font(12.0), lk.text_faint);
        p.with_clip_rect(sr).galley(sr.min, sg, lk.text_faint);
        // 번역 (길면 스크롤)
        let br = Rect::from_min_size(pos2(r.min.x + 16.0, r.min.y + 60.0), vec2(text_w, text_h));
        if g.size().y <= MAX_TEXT_H {
            p.galley(br.min, g, lk.text);
        } else {
            let mut child = ui.new_child(UiBuilder::new().max_rect(br).id_salt("eve-tr-scroll"));
            egui::ScrollArea::vertical().id_salt("eve-tr-scroll").max_height(text_h).show(&mut child, |ui| {
                ui.set_width(text_w - 10.0);
                ui.add(
                    egui::Label::new(egui::RichText::new(text).font(crate::tokens::font(14.0)).color(lk.text)).wrap(),
                );
            });
        }
        let mut br = r.max.x - 10.0;
        let y = r.max.y - 34.0;
        if crate::site::pill(ui, lk, &mut br, y, "닫기", false, "tr-done-close") {
            out.push(Action::Command(Command::TranslateClose));
        }
        if crate::site::pill(ui, lk, &mut br, y, "복사", true, "tr-copy") {
            out.push(Action::Command(Command::TranslateCopy));
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::TranslateView;
    use crate::chrome::tests::{click_at, frames_tweak};
    use crate::chrome::{Action, ChromeState, TabLayout};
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
    fn card_shows_translation_copies_and_closes() {
        let done = TranslateView::Done { source: "Hello world".into(), text: "안녕 세상".into() };
        for (layout, expanded) in [(TabLayout::Vertical, true), (TabLayout::Top, false)] {
            let mut st = ChromeState::default();
            st.layout = layout;
            st.sidebar_expanded = expanded;
            let d = done.clone();
            let set = move |f: &mut crate::chrome::Frame<'_>| f.translate = Some(d.clone());
            let shots = frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &set);
            let last = shots.last().expect("한 장");
            assert!(last.visible("안녕 세상").is_some(), "{layout:?}");
            assert!(last.visible("Hello world").is_some(), "원문 한 줄");
            let copy = last.visible("복사").expect("복사");
            let close = last.visible("닫기").expect("닫기");
            assert!(last.content.contains_rect(copy) && last.content.contains_rect(close));
            assert!(last.covers.iter().any(|c| c.contains(copy.center())), "카드는 덮개");
            let shots = frames_tweak(SIZE, &mut st, None, None, None, None, click_at(copy.center()), &set);
            assert!(commands(&shots).contains(&Command::TranslateCopy));
            let shots = frames_tweak(SIZE, &mut st, None, None, None, None, click_at(close.center()), &set);
            assert!(commands(&shots).contains(&Command::TranslateClose));
        }
    }

    #[test]
    fn working_and_failed_can_be_closed() {
        for v in [TranslateView::Working, TranslateView::Failed("먼저 AI를 연결해 주세요".into())] {
            let mut st = ChromeState::default();
            let v2 = v.clone();
            let set = move |f: &mut crate::chrome::Frame<'_>| f.translate = Some(v2.clone());
            let shots = frames_tweak(SIZE, &mut st, None, None, None, None, vec![vec![]; 2], &set);
            let last = shots.last().expect("한 장");
            let close = last.visible("닫기").or_else(|| last.visible("멈추기")).expect("닫는 단추");
            let shots = frames_tweak(SIZE, &mut st, None, None, None, None, click_at(close.center()), &set);
            assert!(commands(&shots).contains(&Command::TranslateClose), "{v:?}");
        }
    }
}
