//! 메모리 표시와 메모리 창 (`docs/design.md` 4.7).
//!
//! - 켜 두어도 거슬리지 않게: 전체 사용량 하나만 작은 옅은 글씨로. 탭별 수치는 탭에 마우스를 올렸을 때만
//! - 숫자는 앱이 몇 초마다만 바꿔 준다 (숫자가 계속 움직이지 않게)
//! - 전체 사용량을 누르면 메모리 창: 탭별 사용량, 탭 재우기, 안 쓰는 탭 모두 재우기, 재우기 시간, 보관함

use egui::{Align2, Color32, CornerRadius, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::chrome::{Action, Frame, Lamp};
use crate::command::Command;
use crate::icons::{self, Icon};
use crate::tokens::{lerp, motion, radius};

/// 앱이 채워 주는 메모리 정보
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryView {
    /// Eve 전체 (앱 + 웹 콘텐츠 프로세스, 비공유)
    pub total: u64,
    /// 이만큼 넘으면 오래된 탭부터 재운다
    pub budget: u64,
    /// 안 본 지 이만큼(분) 지나면 재운다. 0이면 끔
    pub sleep_after_min: u32,
    pub archived: usize,
}

/// "312 MB", "1.2 GB"
pub fn fmt_bytes(b: u64) -> String {
    let mb = b as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") }
}

/// 재우기 시간 고르기 (분, 0 = 끔)
pub const SLEEP_CHOICES: [(u32, &str); 5] = [(15, "15분"), (30, "30분"), (60, "1시간"), (180, "3시간"), (0, "끔")];

/// 작은 전체 사용량 글자. 누르면 메모리 창을 연다/닫는다. 차지한 폭을 돌려준다
pub(crate) fn total_label(ui: &mut Ui, lk: &Look, m: &MemoryView, at: egui::Pos2, align: Align2) -> (Rect, bool) {
    let text = fmt_bytes(m.total);
    let over = m.budget > 0 && m.total > m.budget;
    let g = ui.painter().layout_no_wrap(text, crate::tokens::font(11.0), lk.text_faint);
    let r = align.anchor_size(at, g.size() + vec2(12.0, 8.0));
    let id = Id::unique("eve-mem-total");
    let resp = ui.interact(r, id, Sense::click());
    let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), motion::color());
    let p = ui.painter();
    p.rect_filled(r, 6.0_f32, lerp(Color32::TRANSPARENT, lk.hover, h));
    // 예산을 넘으면 점 하나로만 알린다 (색 경고로 화면을 시끄럽게 하지 않는다)
    let color = lerp(lk.text_faint, lk.text_dim, h);
    p.galley(r.min + vec2(6.0, 4.0), g, color);
    if over {
        p.circle_filled(pos2(r.max.x - 1.0, r.min.y + 3.0), 2.5, Color32::from_rgb(0xE5, 0x8A, 0x3C));
    }
    let tip =
        format!("Eve 전체 메모리 (앱 + 웹 페이지). 누르면 자세히{}", if over { " · 예산을 넘었습니다" } else { "" });
    let clicked = resp.on_hover_text(tip).clicked();
    (r, clicked)
}

/// 메모리 창. 열려 있으면 카드 자리, 닫기를 누르면 None
pub(crate) fn panel(
    ui: &mut Ui,
    lk: &Look,
    f: &Frame,
    m: &MemoryView,
    anchor: Rect,
    out: &mut Vec<Action>,
) -> Option<Rect> {
    let screen = lk.screen;
    let w = 340.0f32.min(screen.width() - 32.0);
    let rows = f.tabs.len().min(10);
    let h = 150.0 + rows as f32 * 32.0 + 84.0;
    // 기준 글자 근처에 띄운다 (화면 밖으로 나가지 않게)
    let y = if anchor.center().y > screen.center().y { anchor.min.y - 8.0 - h } else { anchor.max.y + 8.0 };
    // 낮은 창에서는 위에 붙이고 휠로 넘긴다
    let (card, shown) = crate::fit::place(ui, screen, Id::unique("eve-mem-scroll"), anchor.min.x, y, w, h);
    let mut clip = crate::fit::clipped(ui, shown);
    let ui = &mut clip;
    let p = ui.painter().clone();
    lk.card(&p, card, radius::float(), Depth::Float);
    let blocker = ui.interact(card, Id::unique("eve-mem-card"), Sense::click());
    let _ = blocker;

    let pad = 16.0;
    let mut yy = card.min.y + pad;
    p.text(pos2(card.min.x + pad, yy), Align2::LEFT_TOP, "메모리", crate::tokens::font(13.0), lk.text_dim);
    let close = Rect::from_min_size(pos2(card.max.x - 36.0, card.min.y + 10.0), vec2(26.0, 26.0));
    let cr = ui.interact(close, Id::unique("eve-mem-close"), Sense::click());
    if cr.hovered() {
        p.rect_filled(close, 13.0_f32, lk.hover);
    }
    icons::paint(&p, close.shrink(7.0), Icon::Close, lk.text_dim);
    if cr.on_hover_text("닫기").clicked() {
        return None;
    }
    yy += 22.0;
    p.text(pos2(card.min.x + pad, yy), Align2::LEFT_TOP, fmt_bytes(m.total), crate::tokens::font(24.0), lk.text);
    if m.budget > 0 {
        p.text(
            pos2(card.max.x - pad, yy + 8.0),
            Align2::RIGHT_TOP,
            format!("예산 {}", fmt_bytes(m.budget)),
            crate::tokens::font(11.0),
            lk.text_faint,
        );
        // 막대: 예산 대비
        let bar = Rect::from_min_size(pos2(card.min.x + pad, yy + 36.0), vec2(w - 2.0 * pad, 4.0));
        p.rect_filled(bar, 2.0_f32, lk.hover);
        let t = (m.total as f32 / m.budget as f32).clamp(0.0, 1.0);
        let fill = Rect::from_min_size(bar.min, vec2(bar.width() * t, bar.height()));
        let c = if t >= 1.0 { Color32::from_rgb(0xE5, 0x8A, 0x3C) } else { lk.accent };
        p.rect_filled(fill, 2.0_f32, c);
    }
    yy += 52.0;

    // 탭별
    p.text(
        pos2(card.min.x + pad, yy),
        Align2::LEFT_TOP,
        "탭 (페이지가 쓰는 몫)",
        crate::tokens::font(11.0),
        lk.text_faint,
    );
    yy += 20.0;
    let mut order: Vec<usize> = (0..f.tabs.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(f.tabs[i].memory.unwrap_or(0)));
    for &i in order.iter().take(rows) {
        let t = &f.tabs[i];
        let row = Rect::from_min_size(pos2(card.min.x + 8.0, yy), vec2(w - 16.0, 30.0));
        let id = Id::unique(("eve-mem-row", i));
        let resp = ui.interact(row, id, Sense::click());
        let hov = resp.hovered();
        if hov {
            p.rect_filled(row, CornerRadius::same(radius::control()), lk.hover);
        }
        let c = pos2(row.min.x + 12.0, row.center().y);
        match t.lamp {
            Lamp::Asleep => {
                p.circle_stroke(c, 3.25, Stroke::new(1.5_f32, lk.text_faint));
            }
            Lamp::Active => {
                p.circle_filled(c, 4.0, lk.accent);
            }
            _ => {
                p.circle_filled(c, 4.0, lk.accent.gamma_multiply(0.55));
            }
        }
        let can_sleep = !matches!(t.lamp, Lamp::Asleep | Lamp::Active);
        let right = row.max.x - if hov && can_sleep { 58.0 } else { 8.0 };
        let size = match (t.lamp, t.memory) {
            (Lamp::Asleep, _) => "잠듦".to_string(),
            (_, Some(b)) => fmt_bytes(b),
            _ => "—".to_string(),
        };
        p.text(pos2(right, row.center().y), Align2::RIGHT_CENTER, &size, crate::tokens::font(12.0), lk.text_faint);
        let tr = Rect::from_min_max(pos2(row.min.x + 24.0, row.min.y), pos2(right - 56.0, row.max.y));
        let color = if t.lamp == Lamp::Asleep { lk.text_faint } else { lk.text };
        p.with_clip_rect(tr).text(
            pos2(tr.min.x, row.center().y),
            Align2::LEFT_CENTER,
            t.label(),
            crate::tokens::font(13.0),
            color,
        );
        if hov && can_sleep {
            let b = Rect::from_min_size(pos2(row.max.x - 52.0, row.min.y + 4.0), vec2(48.0, 22.0));
            let br = ui.interact(b, id.with("sleep"), Sense::click());
            p.rect_stroke(
                b,
                11.0_f32,
                Stroke::new(1.0_f32, if br.hovered() { lk.accent } else { lk.edge_strong }),
                StrokeKind::Inside,
            );
            p.text(b.center(), Align2::CENTER_CENTER, "재우기", crate::tokens::font(11.0), lk.text_dim);
            if br.on_hover_text("이 탭을 엔진에서 내립니다. 누르면 다시 불러옵니다").clicked() {
                out.push(Action::Command(Command::SleepTab(i)));
            }
        } else if resp.clicked() {
            out.push(Action::Activate(i));
        }
        yy += 32.0;
    }
    if f.tabs.len() > rows {
        p.text(
            pos2(card.min.x + pad, yy),
            Align2::LEFT_TOP,
            format!("외 {}개", f.tabs.len() - rows),
            crate::tokens::font(11.0),
            lk.text_faint,
        );
    }

    // 아래: 재우기 시간, 모두 재우기, 보관함
    let by = card.max.y - 76.0;
    p.text(
        pos2(card.min.x + pad, by + 12.0),
        Align2::LEFT_CENTER,
        "안 보면 재우기",
        crate::tokens::font(11.0),
        lk.text_faint,
    );
    let mut cx = card.min.x + pad + 84.0;
    for (mins, label) in SLEEP_CHOICES {
        let g = p.layout_no_wrap(label.to_string(), crate::tokens::font(11.0), lk.text);
        let chip = Rect::from_min_size(pos2(cx, by + 1.0), vec2(g.size().x + 14.0, 22.0));
        let id = Id::unique(("eve-mem-chip", mins));
        let r = ui.interact(chip, id, Sense::click());
        let on = m.sleep_after_min == mins;
        p.rect_filled(
            chip,
            11.0_f32,
            if on {
                lk.accent
            } else if r.hovered() {
                lk.selected
            } else {
                lk.hover
            },
        );
        p.galley(chip.min + vec2(7.0, 11.0 - g.size().y / 2.0), g, if on { lk.on_accent } else { lk.text_dim });
        if r.clicked() {
            out.push(Action::Command(Command::SetSleepAfter(mins)));
        }
        cx = chip.max.x + 4.0;
    }
    let buttons =
        [("안 쓰는 탭 모두 재우기", true), (if m.archived > 0 { "보관함" } else { "보관함 비어 있음" }, false)];
    let mut bx = card.min.x + pad;
    for (label, primary) in buttons {
        let g = p.layout_no_wrap(label.to_string(), crate::tokens::font(12.0), lk.text);
        let label_w = g.size().x + if !primary && m.archived > 0 { 30.0 } else { 20.0 };
        let b = Rect::from_min_size(pos2(bx, by + 34.0), vec2(label_w, 28.0));
        let r = ui.interact(b, Id::unique(("eve-mem-btn", label)), Sense::click());
        let enabled = primary || m.archived > 0;
        let fill = if primary {
            lk.accent
        } else if r.hovered() && enabled {
            lk.selected
        } else {
            lk.hover
        };
        p.rect_filled(b, 14.0_f32, fill);
        let tc = if primary {
            lk.on_accent
        } else if enabled {
            lk.text
        } else {
            lk.text_faint
        };
        p.galley(pos2(b.min.x + 10.0, b.center().y - g.size().y / 2.0), g, tc);
        if !primary && m.archived > 0 {
            p.text(
                pos2(b.max.x - 10.0, b.center().y),
                Align2::RIGHT_CENTER,
                m.archived.to_string(),
                crate::tokens::font(11.0),
                lk.text_faint,
            );
        }
        if r.clicked() && enabled {
            out.push(Action::Command(if primary { Command::SleepUnused } else { Command::ShowArchive }));
        }
        bx = b.max.x + 8.0;
    }
    Some(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_with_many_tabs_fits_a_short_window_and_scrolls() {
        use crate::chrome::ChromeState;
        use crate::chrome::tests::{frames_tabs, tab};
        use egui::{pos2, vec2};
        let small = vec2(640.0, 400.0);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), small);
        let tabs: Vec<_> = (0..12).map(|i| tab(&format!("탭 {i}"), "https://a.example/")).collect();
        let mut st = ChromeState::default();
        st.memory_panel = true;
        let m = MemoryView { total: 300 << 20, budget: 0, sleep_after_min: 30, archived: 0 };
        let set = move |f: &mut crate::chrome::Frame<'_>| f.memory = Some(m);
        let shots = frames_tabs(small, &mut st, &tabs, vec![vec![]; 2], &set);
        let last = shots.last().expect("한 장");
        let card = last.covers.iter().find(|c| c.width() < 400.0).copied().expect("메모리 패널");
        assert!(screen.contains_rect(card), "{card:?}");
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -600.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        };
        let inputs = std::iter::once(vec![egui::Event::PointerMoved(card.center()), wheel])
            .chain(std::iter::repeat_n(vec![], 40));
        let shots = frames_tabs(small, &mut st, &tabs, inputs.collect(), &set);
        let last = shots.last().expect("한 장");
        let all = last.visible("안 쓰는 탭 모두 재우기").expect("내린 뒤 맨 아래 단추");
        assert!(screen.contains_rect(all), "{all:?}");
    }

    #[test]
    fn bytes_format() {
        assert_eq!(fmt_bytes(312 * 1024 * 1024), "312 MB");
        assert_eq!(fmt_bytes(1536 * 1024 * 1024), "1.5 GB");
        assert_eq!(fmt_bytes(0), "0 MB");
    }
}
