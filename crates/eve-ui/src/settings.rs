//! 설정 창 (`docs/design.md` 10.1): 가운데 760×520, 왼쪽 항목 목록, 오른쪽 내용은 세로 스크롤.
//!
//! 이번에는 "모양"(테마·밝기·강조색·AI 테마·유리·모서리·글자·움직임)과 "탭과 창"만 있다.
//! 바꾸면 바로 명령을 보내고 앱이 즉시 적용·저장한다 ("저장" 버튼 없음).
//! 막대(흐림·불투명도·색상)는 끄는 동안에는 창 안에서만 값을 보여 주고, 놓을 때 한 번 보낸다
//! (흐림을 바꾸면 배경 흐림 그림을 다시 만들어야 해서 끄는 내내 보내면 버벅인다).

use egui::{Align2, Color32, CornerRadius, Id, Painter, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use eve_theme::{Mode, ModeChoice};

use crate::backdrop::{Depth, Look};
use crate::chrome::{Action, ChromeState, ControlsSide, TabLayout};
use crate::command::Command;
use crate::icons::{self, Icon};
use crate::tokens::{Corners, Motion, Style, TextSize, font, radius};

/// 설정 창의 항목
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsPage {
    #[default]
    Look,
    Tabs,
}

/// AI 테마 만들기의 상태
#[derive(Clone, Debug, Default, PartialEq)]
pub enum AiThemeState {
    #[default]
    Idle,
    Working,
    /// 만든 테마를 미리 보는 중 (적용 또는 되돌리기를 기다린다)
    Preview {
        name: String,
    },
    Failed(String),
}

/// 설정 창에 그릴 값 (앱이 지금 설정에서 만든다)
#[derive(Clone, Debug)]
pub struct SettingsView {
    pub page: SettingsPage,
    /// 지금 공간의 테마 (기본 테마 이름 | "color" | "file" | "glow")
    pub theme: String,
    /// 기본 테마 (이름, 한국어 이름, 견본 색)
    pub themes: Vec<(String, String, Color32)>,
    pub mode: ModeChoice,
    /// 강조색 색상각 (None이면 테마 색)
    pub accent: Option<f32>,
    /// "내 색" 테마의 색상각
    pub hue: f32,
    pub style: Style,
    pub layout: TabLayout,
    pub sidebar: bool,
    pub controls_right: bool,
    pub focus: bool,
    pub window_wallpaper: bool,
    /// 글자를 고르면 검색 칩
    pub pick_chip: bool,
    /// 끌어서 검색
    pub drag_search: bool,
    /// 위험한 사이트 경고
    pub safe_browsing: bool,
    pub ai: AiThemeState,
    /// AI를 쓸 수 있게 설정했는가
    pub ai_ready: bool,
}

/// 창 크기 (화면이 작으면 `화면 − 48px`까지 줄인다)
const WIN: (f32, f32) = (760.0, 520.0);
/// 왼쪽 항목 목록 폭
const LIST_W: f32 = 184.0;
/// 한 줄의 최소 높이
const ROW_H: f32 = 52.0;
/// 꺼진 줄의 불투명도
const DIM: f32 = 0.45;

fn hue_color(h: f32) -> Color32 {
    let c = eve_theme::Oklch::new(0.70, 0.13, h as f64).to_rgb();
    Color32::from_rgb(c.0, c.1, c.2)
}

/// 설정 창을 그린다. 창 자리를 돌려준다
pub(crate) fn panel(ui: &mut Ui, lk: &Look, st: &mut ChromeState, v: &SettingsView, out: &mut Vec<Action>) -> Rect {
    let screen = lk.screen;
    let size = vec2(WIN.0.min(screen.width() - 48.0).max(320.0), WIN.1.min(screen.height() - 48.0).max(240.0));
    let card = Rect::from_center_size(screen.center(), size).intersect(screen.shrink(8.0));
    st.settings_card = card;
    // 설정 창은 불투명한 떠 있는 면 (글이 늘 잘 읽히게)
    let solid = Look { pal: lk.pal, backdrop: None, glass: false, screen, see_through: false, desk: None };
    let p = ui.painter().clone();
    solid.card(&p, card, radius::float(), Depth::Float);
    let _blocker = ui.interact(card, Id::unique("eve-set-card"), Sense::click());

    // 왼쪽 항목 목록
    let list = Rect::from_min_size(card.min, vec2(LIST_W, card.height()));
    p.line_segment(
        [pos2(list.max.x, card.min.y + 12.0), pos2(list.max.x, card.max.y - 12.0)],
        Stroke::new(1.0_f32, lk.edge),
    );
    p.text(pos2(list.min.x + 20.0, card.min.y + 20.0), Align2::LEFT_TOP, "설정", font(15.0), lk.text);
    let pages = [(SettingsPage::Look, Icon::Theme, "모양"), (SettingsPage::Tabs, Icon::LayoutSide, "탭과 창")];
    for (i, (page, icon, label)) in pages.into_iter().enumerate() {
        let r =
            Rect::from_min_size(pos2(list.min.x + 8.0, card.min.y + 56.0 + i as f32 * 40.0), vec2(LIST_W - 16.0, 36.0));
        let resp = ui.interact(r, Id::unique(("eve-set-page", i)), Sense::click());
        let on = v.page == page;
        let cr = CornerRadius::same(radius::control());
        if on {
            p.rect_filled(r, cr, lk.selected);
        } else if resp.hovered() {
            p.rect_filled(r, cr, lk.hover);
        }
        let ir = Rect::from_min_size(pos2(r.min.x + 12.0, r.center().y - 8.0), vec2(16.0, 16.0));
        icons::paint(&p, ir, icon, if on { lk.accent } else { lk.text_dim });
        p.text(
            pos2(ir.max.x + 10.0, r.center().y),
            Align2::LEFT_CENTER,
            label,
            font(13.0),
            if on { lk.text } else { lk.text_dim },
        );
        if resp.clicked() && !on {
            out.push(Action::Command(Command::OpenSettings(Some(page))));
        }
    }

    // 닫기
    let close = Rect::from_min_size(pos2(card.max.x - 38.0, card.min.y + 12.0), vec2(26.0, 26.0));
    let cr = ui.interact(close, Id::unique("eve-set-close"), Sense::click());
    if cr.hovered() {
        p.rect_filled(close, 13.0_f32, lk.hover);
    }
    icons::paint(&p, close.shrink(7.0), Icon::Close, lk.text_dim);
    if cr.on_hover_text("닫기 (Esc)").clicked() {
        out.push(Action::Command(Command::CloseSettings));
    }

    // 오른쪽: 제목, (AI 미리보기 띠), 스크롤되는 줄들
    let right = Rect::from_min_max(pos2(list.max.x + 1.0, card.min.y), card.max);
    let title = if v.page == SettingsPage::Look { "모양" } else { "탭과 창" };
    p.text(pos2(right.min.x + 24.0, card.min.y + 20.0), Align2::LEFT_TOP, title, font(15.0), lk.text);
    let mut top = card.min.y + 52.0;
    if let (SettingsPage::Look, AiThemeState::Preview { name }) = (v.page, &v.ai) {
        let band = Rect::from_min_size(pos2(right.min.x + 16.0, top), vec2(right.width() - 32.0, 44.0));
        let bcr = CornerRadius::same(radius::control());
        p.rect_filled(band, bcr, lk.accent.gamma_multiply(0.16));
        p.rect_stroke(band, bcr, Stroke::new(1.0_f32, lk.accent.gamma_multiply(0.6)), StrokeKind::Inside);
        let (undo, ur) = crate::ai::text_btn(
            ui,
            lk,
            pos2(band.max.x - 8.0, band.min.y + 7.0),
            "되돌리기",
            false,
            true,
            "set-ai-undo",
        );
        let (apply, _) =
            crate::ai::text_btn(ui, lk, pos2(ur.min.x - 6.0, band.min.y + 7.0), "적용", true, true, "set-ai-apply");
        let label = format!("{name} 미리 보는 중");
        p.with_clip_rect(Rect::from_min_max(band.min, pos2(ur.min.x - 80.0, band.max.y))).text(
            pos2(band.min.x + 14.0, band.center().y),
            Align2::LEFT_CENTER,
            label,
            font(13.0),
            lk.text,
        );
        if apply {
            out.push(Action::Command(Command::AiThemeApply));
        }
        if undo {
            out.push(Action::Command(Command::AiThemeUndo));
        }
        top = band.max.y + 8.0;
    }
    let area = Rect::from_min_max(pos2(right.min.x + 8.0, top), pos2(right.max.x - 8.0, card.max.y - 8.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
    let mut scroll = egui::ScrollArea::vertical().id_salt(("eve-settings", v.page as u8)).auto_shrink([false, false]);
    if let Some(y) = st.settings_scroll.take() {
        scroll = scroll.vertical_scroll_offset(y);
    }
    scroll.show(&mut child, |ui| match v.page {
        SettingsPage::Look => look_page(ui, lk, st, v, out),
        SettingsPage::Tabs => tabs_page(ui, lk, v, out),
    });
    card
}

/// 한 줄을 잡고 왼쪽에 이름·설명을 그린다. 줄 자리를 돌려준다
fn row(ui: &mut Ui, lk: &Look, h: f32, name: &str, desc: &str, ctrl_w: f32, dim: bool) -> Rect {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h.max(ROW_H)), Sense::hover());
    let mut p = ui.painter().clone();
    p.line_segment([pos2(r.min.x + 16.0, r.max.y), pos2(r.max.x - 16.0, r.max.y)], Stroke::new(1.0_f32, lk.edge));
    if dim {
        p.multiply_opacity(DIM);
    }
    let text = Rect::from_min_max(pos2(r.min.x + 16.0, r.min.y), pos2(r.max.x - 16.0 - ctrl_w - 16.0, r.max.y));
    let p = p.with_clip_rect(text.intersect(ui.clip_rect()));
    // 이름·설명은 줄 위쪽 52px 안에서 가운데 (키가 큰 줄은 조작이 그 아래에 온다)
    let mid = r.min.y + ROW_H / 2.0;
    if desc.is_empty() {
        p.text(pos2(text.min.x, mid), Align2::LEFT_CENTER, name, font(13.0), lk.text);
    } else {
        p.text(pos2(text.min.x, mid - 1.0), Align2::LEFT_BOTTOM, name, font(13.0), lk.text);
        p.text(pos2(text.min.x, mid + 2.0), Align2::LEFT_TOP, desc, font(12.0), lk.text_faint);
    }
    r
}

/// 줄 오른쪽 위 52px 안에 세로 가운데로 놓을 조작 자리
fn ctrl(r: Rect, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(r.max.x - 16.0 - w, r.min.y + (ROW_H - h) / 2.0), vec2(w, h))
}

/// 꺼진 줄의 조작을 그릴 Ui (흐리고 누를 수 없다)
fn dimmed(ui: &mut Ui, r: Rect) -> Ui {
    let mut c = ui.new_child(UiBuilder::new().max_rect(r));
    c.multiply_opacity(DIM / c.visuals().disabled_alpha());
    c.disable();
    c
}

/// 하나 고르기 (알약 모양). 고른 칸은 그림자 없이 떠 있는 면 + 테두리 (설정 창은 줄이 촘촘해 그림자가 번진다)
fn seg<T: Copy + PartialEq>(ui: &mut Ui, lk: &Look, r: Rect, opts: &[(T, &str)], cur: T, key: &str) -> Option<T> {
    let cr = CornerRadius::same(radius::control());
    let inner = CornerRadius::same(radius::control().saturating_sub(2));
    ui.painter().rect_filled(r, cr, lk.hover);
    let w = r.width() / opts.len() as f32;
    let mut out = None;
    for (i, (val, label)) in opts.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(r.min.x + w * i as f32, r.min.y), vec2(w, r.height())).shrink(3.0);
        let resp = ui.interact(cell, Id::unique(("eve-set-seg", key, i)), Sense::click());
        let on = *val == cur;
        let p = ui.painter();
        if on {
            p.rect_filled(cell, inner, lk.float);
            p.rect_stroke(cell, inner, Stroke::new(1.0_f32, lk.edge_strong), StrokeKind::Inside);
        } else if resp.hovered() {
            p.rect_filled(cell, inner, lk.selected);
        }
        p.text(cell.center(), Align2::CENTER_CENTER, *label, font(12.5), if on { lk.text } else { lk.text_dim });
        if resp.clicked() && !on {
            out = Some(*val);
        }
    }
    out
}

/// 막대 바탕을 직접 그리는 함수 (색상 막대)
type Track<'a> = &'a dyn Fn(&Painter, Rect);

/// 가로 막대. 누르거나 끌기를 마치면 새 값을 돌려준다 (끄는 동안에는 그 값을 그린다)
#[allow(clippy::too_many_arguments)]
fn slider(
    ui: &mut Ui,
    lk: &Look,
    r: Rect,
    value: f32,
    range: (f32, f32),
    key: &str,
    track: Option<Track>,
    show_knob: bool,
) -> (Option<f32>, f32) {
    let id = Id::unique(("eve-set-slider", key));
    let hit = r.expand2(vec2(6.0, 8.0));
    let resp = ui.interact(hit, id, Sense::click_and_drag());
    let to_value = |x: f32| {
        let t = ((x - r.min.x) / r.width()).clamp(0.0, 1.0);
        (range.0 + t * (range.1 - range.0)).round()
    };
    let mut done = None;
    let mut shown = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(value);
    if let Some(pos) = resp.interact_pointer_pos()
        && (resp.dragged() || resp.clicked() || resp.drag_stopped())
    {
        shown = to_value(pos.x);
        ui.data_mut(|d| d.insert_temp(id, shown));
    }
    if resp.clicked() || resp.drag_stopped() {
        ui.data_mut(|d| d.remove::<f32>(id));
        done = Some(shown);
    }
    let p = ui.painter();
    let bar = Rect::from_center_size(r.center(), vec2(r.width(), 6.0));
    let t = ((shown - range.0) / (range.1 - range.0)).clamp(0.0, 1.0);
    let kx = r.min.x + t * r.width();
    match track {
        Some(paint) => paint(p, Rect::from_center_size(r.center(), vec2(r.width(), 12.0))),
        None => {
            p.rect_filled(bar, 3.0_f32, lk.selected);
            p.rect_filled(Rect::from_min_max(bar.min, pos2(kx, bar.max.y)), 3.0_f32, lk.accent);
        }
    }
    if show_knob {
        let k = pos2(kx, r.center().y);
        p.circle_filled(k, 8.0, lk.float);
        p.circle_stroke(k, 8.0, Stroke::new(if resp.hovered() || resp.dragged() { 2.0 } else { 1.5 }, lk.edge_strong));
    }
    (done, shown)
}

fn look_page(ui: &mut Ui, lk: &Look, st: &mut ChromeState, v: &SettingsView, out: &mut Vec<Action>) {
    let mut cmd = |c: Command| out.push(Action::Command(c));
    let s = v.style;

    // 테마: 견본 칩 (기본 6개 + 내 색 + 그림…)
    let w = ui.available_width();
    let per = (((w - 32.0) / 64.0).floor() as usize).max(1);
    let n = v.themes.len() + 2;
    let lines = n.div_ceil(per);
    let r = row(
        ui,
        lk,
        52.0 + lines as f32 * 70.0 + 6.0,
        "테마",
        "이 공간의 색 · 그림을 창에 끌어다 놓아도 됩니다",
        0.0,
        false,
    );
    for i in 0..n {
        let cell = Rect::from_min_size(
            pos2(r.min.x + 16.0 + (i % per) as f32 * 64.0, r.min.y + 52.0 + (i / per) as f32 * 70.0),
            vec2(60.0, 64.0),
        );
        let (id, label, on) = match i {
            i if i < v.themes.len() => {
                let t = &v.themes[i];
                (t.0.as_str(), t.1.as_str(), v.theme == t.0)
            }
            i if i == v.themes.len() => ("color", "내 색", v.theme == "color"),
            _ => ("file", "그림…", v.theme == "file"),
        };
        let resp = ui.interact(cell, Id::unique(("eve-set-theme", i)), Sense::click());
        let sw = Rect::from_min_size(pos2(cell.center().x - 24.0, cell.min.y + 2.0), vec2(48.0, 36.0));
        let p = ui.painter();
        let cr = CornerRadius::same(radius::control());
        match id {
            "file" => {
                p.rect_filled(sw, cr, lk.hover);
                p.rect_stroke(sw, cr, Stroke::new(1.0_f32, lk.edge), StrokeKind::Inside);
                icons::paint(p, Rect::from_center_size(sw.center(), vec2(18.0, 18.0)), Icon::Theme, lk.text_dim);
            }
            "color" => {
                p.rect_filled(sw, cr, hue_color(v.hue));
            }
            _ => {
                p.rect_filled(sw, cr, v.themes[i].2);
            }
        }
        if on {
            p.rect_stroke(
                sw.expand(3.0),
                CornerRadius::same(radius::control() + 3),
                Stroke::new(2.0, lk.accent),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            p.rect_stroke(
                sw.expand(3.0),
                CornerRadius::same(radius::control() + 3),
                Stroke::new(1.0, lk.edge_strong),
                StrokeKind::Inside,
            );
        }
        p.text(
            pos2(cell.center().x, sw.max.y + 8.0),
            Align2::CENTER_TOP,
            label,
            font(11.5),
            if on { lk.text } else { lk.text_dim },
        );
        if resp
            .on_hover_text(if id == "file" {
                "그림 파일 경로를 입력하거나 창에 끌어다 놓기"
            } else {
                label
            })
            .clicked()
        {
            if id == "file" {
                st.open_palette_with("배경 ");
            } else if !on {
                cmd(Command::Theme(id.into()));
            }
        }
    }

    // 밝기
    let r = row(ui, lk, ROW_H, "밝기", "자동은 배경 그림에 맞춥니다", 216.0, false);
    let modes = [
        (ModeChoice::FollowBackground, "자동"),
        (ModeChoice::Force(Mode::Dark), "어둡게"),
        (ModeChoice::Force(Mode::Light), "밝게"),
    ];
    if let Some(m) = seg(ui, lk, ctrl(r, 216.0, 30.0), &modes, v.mode, "set-mode") {
        cmd(Command::SetMode(m));
    }

    // 강조색: 테마 색 ↔ 색상 막대 ("내 색"이면 막대가 바탕색도 바꾼다)
    let own = v.theme == "color";
    let desc = if own { "막대가 바탕색도 바꿉니다" } else { "글자 대비는 늘 지켜집니다" };
    let r = row(ui, lk, ROW_H, "강조색", desc, 260.0, false);
    let c = ctrl(r, 260.0, 28.0);
    if !own {
        let pill = Rect::from_min_size(c.min, vec2(76.0, 28.0));
        let resp = ui.interact(pill, Id::unique("eve-set-accent-auto"), Sense::click());
        let on = v.accent.is_none();
        let p = ui.painter();
        p.rect_filled(
            pill,
            14.0_f32,
            if on {
                lk.selected
            } else if resp.hovered() {
                lk.hover
            } else {
                Color32::TRANSPARENT
            },
        );
        p.rect_stroke(pill, 14.0_f32, Stroke::new(1.0_f32, if on { lk.accent } else { lk.edge }), StrokeKind::Inside);
        p.text(pill.center(), Align2::CENTER_CENTER, "테마 색", font(12.0), if on { lk.text } else { lk.text_dim });
        if resp.clicked() && !on {
            cmd(Command::SetAccent(None));
        }
    }
    let bar = Rect::from_min_max(pos2(c.max.x - 168.0, c.min.y), c.max);
    let cur = if own { Some(v.hue) } else { v.accent };
    let rainbow = |p: &Painter, r: Rect| {
        let steps = 36;
        let sw = r.width() / steps as f32;
        for k in 0..steps {
            let x = r.min.x + k as f32 * sw;
            let cell = Rect::from_min_max(pos2(x, r.min.y), pos2(x + sw + 0.5, r.max.y));
            p.rect_filled(cell, 0.0_f32, hue_color(k as f32 * 360.0 / steps as f32));
        }
        p.rect_stroke(r, 0.0_f32, Stroke::new(1.0_f32, lk.edge), StrokeKind::Inside);
    };
    let (done, _) = slider(ui, lk, bar, cur.unwrap_or(180.0), (0.0, 359.0), "accent", Some(&rainbow), cur.is_some());
    if let Some(h) = done {
        cmd(if own { Command::SetHue(h) } else { Command::SetAccent(Some(h)) });
    }

    // AI로 만들기
    let working = v.ai == AiThemeState::Working;
    let desc = match &v.ai {
        _ if !v.ai_ready => "AI를 설정하면 말로 테마를 만들 수 있습니다".to_string(),
        AiThemeState::Idle => "예: 벚꽃 느낌으로, 차분한 바다색".to_string(),
        AiThemeState::Working => "만드는 중…".to_string(),
        AiThemeState::Preview { .. } => "위에서 적용하거나 되돌리세요".to_string(),
        AiThemeState::Failed(e) => e.clone(),
    };
    // AI가 꺼져 있으면 단추 하나뿐이라 설명 자리를 넓힌다
    let cw = if v.ai_ready { 300.0 } else { 120.0 };
    let r = row(ui, lk, ROW_H, "AI로 만들기", &desc, cw, !v.ai_ready);
    let c = ctrl(r, cw, 30.0);
    let mut out_cmds = vec![];
    if v.ai_ready {
        let (go, br) = crate::ai::text_btn(
            ui,
            lk,
            pos2(c.max.x, c.min.y),
            "만들기",
            true,
            !working && !st.settings_draft.trim().is_empty(),
            "set-ai-make",
        );
        let fr = Rect::from_min_max(c.min, pos2(br.min.x - 8.0, c.max.y));
        let p = ui.painter();
        p.rect_filled(fr, CornerRadius::same(radius::control()), lk.hover);
        p.rect_stroke(fr, CornerRadius::same(radius::control()), Stroke::new(1.0_f32, lk.edge), StrokeKind::Inside);
        let inner = fr.shrink2(vec2(10.0, 6.0));
        let mut fc = ui.new_child(UiBuilder::new().max_rect(inner));
        let resp = fc.add_sized(
            inner.size(),
            egui::TextEdit::singleline(&mut st.settings_draft)
                .id(Id::unique("eve-set-ai-field"))
                .frame(egui::Frame::NONE)
                .font(font(13.0))
                .text_color(lk.text)
                .hint_text("어떤 느낌으로?"),
        );
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let what = st.settings_draft.trim().to_string();
        if (go || enter) && !working && !what.is_empty() {
            out_cmds.push(Command::AiTheme(what));
        }
        if working {
            egui::Spinner::new()
                .size(13.0)
                .color(lk.text_faint)
                .paint_at(ui, Rect::from_center_size(pos2(fr.max.x - 14.0, fr.center().y), vec2(13.0, 13.0)));
        }
    } else {
        let (open, _) =
            crate::ai::text_btn(ui, lk, pos2(c.max.x, c.min.y), "AI 설정 열기", false, true, "set-ai-setup");
        if open {
            st.ai.show(crate::ai::AiTab::Chat);
            out_cmds.push(Command::CloseSettings);
        }
    }
    for c in out_cmds {
        cmd(c);
    }

    // 유리 효과
    let r = row(ui, lk, ROW_H, "유리 효과", "카드 뒤 배경이 흐리게 비칩니다", 36.0, false);
    if crate::site::switch(ui, lk, ctrl(r, 36.0, 20.0), s.glass, Id::unique("eve-set-glass")) {
        cmd(Command::ToggleGlass);
    }

    // 흐림·불투명도 (유리가 꺼지면 흐리게, 누를 수 없게)
    let r = row(ui, lk, ROW_H, "흐림", "유리 뒤 배경을 얼마나 흐리게", 220.0, !s.glass);
    {
        let c = ctrl(r, 220.0, 20.0);
        let mut d;
        let ui = if s.glass {
            &mut *ui
        } else {
            d = dimmed(ui, r);
            &mut d
        };
        let bar = Rect::from_min_max(c.min, pos2(c.max.x - 44.0, c.max.y));
        let (done, shown) = slider(ui, lk, bar, s.blur as f32, (8.0, 40.0), "blur", None, true);
        ui.painter().text(
            pos2(c.max.x, c.center().y),
            Align2::RIGHT_CENTER,
            format!("{}", shown as u8),
            font(12.0),
            lk.text_dim,
        );
        if let Some(b) = done.filter(|_| s.glass) {
            cmd(Command::SetStyle(Style { blur: b as u8, ..s }));
        }
    }
    let r = row(ui, lk, ROW_H, "불투명도", "자동 값 위에 더합니다 (읽기 쉬움은 늘 지킴)", 220.0, !s.glass);
    {
        let c = ctrl(r, 220.0, 20.0);
        let mut d;
        let ui = if s.glass {
            &mut *ui
        } else {
            d = dimmed(ui, r);
            &mut d
        };
        let bar = Rect::from_min_max(c.min, pos2(c.max.x - 44.0, c.max.y));
        let (done, shown) = slider(ui, lk, bar, s.opacity as f32, (0.0, 40.0), "opacity", None, true);
        ui.painter().text(
            pos2(c.max.x, c.center().y),
            Align2::RIGHT_CENTER,
            format!("+{}%", shown as u8),
            font(12.0),
            lk.text_dim,
        );
        if let Some(o) = done.filter(|_| s.glass) {
            cmd(Command::SetStyle(Style { opacity: o as u8, ..s }));
        }
    }

    let r = row(ui, lk, ROW_H, "가장자리 빛", "카드 위쪽의 얇은 밝은 선", 36.0, false);
    if crate::site::switch(ui, lk, ctrl(r, 36.0, 20.0), s.edge_light, Id::unique("eve-set-edge")) {
        cmd(Command::SetStyle(Style { edge_light: !s.edge_light, ..s }));
    }

    let r = row(ui, lk, ROW_H, "모서리", "", 216.0, false);
    let opts = [(Corners::Sharp, "각지게"), (Corners::Normal, "보통"), (Corners::Round, "둥글게")];
    if let Some(c) = seg(ui, lk, ctrl(r, 216.0, 30.0), &opts, s.corners, "set-corners") {
        cmd(Command::SetStyle(Style { corners: c, ..s }));
    }
    let r = row(ui, lk, ROW_H, "글자 크기", "", 216.0, false);
    let opts = [(TextSize::Small, "작게"), (TextSize::Normal, "보통"), (TextSize::Large, "크게")];
    if let Some(t) = seg(ui, lk, ctrl(r, 216.0, 30.0), &opts, s.text, "set-text") {
        cmd(Command::SetStyle(Style { text: t, ..s }));
    }
    let r = row(ui, lk, ROW_H, "움직임", "끔이면 바로 바뀝니다", 260.0, false);
    let opts = [(Motion::Off, "끔"), (Motion::Fast, "빠르게"), (Motion::Normal, "보통"), (Motion::Slow, "느리게")];
    if let Some(m) = seg(ui, lk, ctrl(r, 260.0, 30.0), &opts, s.motion, "set-motion") {
        cmd(Command::SetStyle(Style { motion: m, ..s }));
    }

    // 맨 아래: 내보내기, 기본값으로
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    let y = r.min.y + 17.0;
    let (reset, rr) = crate::ai::text_btn(ui, lk, pos2(r.max.x - 16.0, y), "기본값으로", false, true, "set-reset");
    let (export, _) = crate::ai::text_btn(ui, lk, pos2(rr.min.x - 8.0, y), "테마 내보내기", false, true, "set-export");
    if export {
        cmd(Command::ThemeExport);
    }
    if reset {
        cmd(Command::ResetLook);
    }
}

fn tabs_page(ui: &mut Ui, lk: &Look, v: &SettingsView, out: &mut Vec<Action>) {
    let mut cmd = |c: Command| out.push(Action::Command(c));
    let r = row(ui, lk, ROW_H, "탭 위치", "세로 탭은 왼쪽, 상단 탭은 위에", 160.0, false);
    let opts = [(TabLayout::Vertical, "세로"), (TabLayout::Top, "상단")];
    if let Some(l) = seg(ui, lk, ctrl(r, 160.0, 30.0), &opts, v.layout, "set-layout") {
        cmd(Command::SetLayout(l));
    }
    let vertical = v.layout == TabLayout::Vertical;
    let key = if cfg!(target_os = "macos") { "⌘\\" } else { "Ctrl+\\" };
    let desc = format!("세로 탭에서 탭 이름까지 보이게 ({key})");
    let r = row(ui, lk, ROW_H, "사이드바 펼치기", &desc, 36.0, !vertical);
    {
        let mut d;
        let ui = if vertical {
            &mut *ui
        } else {
            d = dimmed(ui, r);
            &mut d
        };
        if crate::site::switch(ui, lk, ctrl(r, 36.0, 20.0), v.sidebar, Id::unique("eve-set-sidebar")) && vertical {
            cmd(Command::ToggleSidebar);
        }
    }
    let r = row(ui, lk, ROW_H, "창 버튼 위치", "닫기·최소화·최대화", 160.0, false);
    let side = if v.controls_right { ControlsSide::Right } else { ControlsSide::Left };
    let opts = [(ControlsSide::Left, "왼쪽"), (ControlsSide::Right, "오른쪽")];
    if seg(ui, lk, ctrl(r, 160.0, 30.0), &opts, side, "set-controls").is_some() {
        cmd(Command::ToggleControlsSide);
    }
    let r = row(ui, lk, ROW_H, "집중 모드", "페이지만 보이고 가장자리에 머물면 UI가 나옵니다", 36.0, false);
    if crate::site::switch(ui, lk, ctrl(r, 36.0, 20.0), v.focus, Id::unique("eve-set-focus")) {
        cmd(Command::ToggleFocus);
    }
    let r = row(ui, lk, ROW_H, "배경을 창 전체에", "끄면 배경 그림은 새 탭에만", 36.0, false);
    if crate::site::switch(ui, lk, ctrl(r, 36.0, 20.0), v.window_wallpaper, Id::unique("eve-set-wall")) {
        cmd(Command::ToggleWindowWallpaper);
    }
    let r = row(ui, lk, ROW_H, "글자를 고르면 검색 칩", "페이지에서 고른 글을 검색·번역·AI에게 묻기", 36.0, false);
    if crate::site::switch(ui, lk, ctrl(r, 36.0, 20.0), v.pick_chip, Id::unique("eve-set-pick")) {
        cmd(Command::TogglePickChip);
    }
    let r = row(
        ui,
        lk,
        ROW_H,
        "끌어 놓아 검색",
        "고른 글·링크를 페이지 빈 곳에 끌어 놓으면 새 탭에서 검색·열기",
        36.0,
        false,
    );
    if crate::site::switch(ui, lk, ctrl(r, 36.0, 20.0), v.drag_search, Id::unique("eve-set-drag")) {
        cmd(Command::ToggleDragSearch);
    }
    let r = row(ui, lk, ROW_H, "위험한 사이트 경고", "공개 악성·피싱 목록으로 이 컴퓨터에서 확인합니다", 36.0, false);
    if crate::site::switch(ui, lk, ctrl(r, 36.0, 20.0), v.safe_browsing, Id::unique("eve-set-safe")) {
        cmd(Command::ToggleSafeBrowsing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::tests::{Shot, click_at, frames};

    fn view() -> SettingsView {
        let themes =
            [("ink", "먹"), ("dusk", "노을"), ("city", "도시"), ("moss", "이끼"), ("dawn", "새벽"), ("paper", "종이")];
        SettingsView {
            page: SettingsPage::Look,
            theme: "ink".into(),
            themes: themes
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string(), Color32::from_rgb(90, 110, 200)))
                .collect(),
            mode: ModeChoice::FollowBackground,
            accent: None,
            hue: 262.0,
            style: Style::DEFAULT,
            layout: TabLayout::Vertical,
            sidebar: true,
            controls_right: false,
            focus: false,
            window_wallpaper: false,
            pick_chip: true,
            drag_search: true,
            safe_browsing: true,
            ai: AiThemeState::Idle,
            ai_ready: true,
        }
    }

    fn st() -> ChromeState {
        let mut s = ChromeState::default();
        s.sidebar_expanded = true;
        s
    }

    const BIG: egui::Vec2 = egui::vec2(1280.0, 800.0);
    const SMALL: egui::Vec2 = egui::vec2(800.0, 560.0);

    fn commands(shots: &[Shot]) -> Vec<Command> {
        shots
            .iter()
            .flat_map(|s| s.actions.iter())
            .filter_map(|a| match a {
                Action::Command(c) => Some(c.clone()),
                _ => None,
            })
            .collect()
    }

    /// 한 장 그려 `text`가 보이는 자리를 찾고, 그것을 누른 결과의 명령
    fn click_text(v: &SettingsView, scroll: Option<f32>, text: &str) -> Vec<Command> {
        let mut s = st();
        s.settings_scroll = scroll;
        let first = frames(BIG, &mut s, None, Some(v), vec![vec![], vec![]]);
        let r = first[1].visible(text).unwrap_or_else(|| panic!("'{text}'이 보이지 않음"));
        let mut s = st();
        s.settings_scroll = scroll;
        commands(&frames(BIG, &mut s, None, Some(v), click_at(r.center())))
    }

    /// 이름이 `text`인 줄의 오른쪽 끝 스위치를 누른 명령 (스위치 자리를 오른쪽부터 찾는다)
    fn click_switch(v: &SettingsView, text: &str) -> Vec<Command> {
        let mut s = st();
        let first = frames(BIG, &mut s, None, Some(v), vec![vec![], vec![]]);
        let y = first[1].visible(text).unwrap_or_else(|| panic!("'{text}'이 보이지 않음")).center().y + 9.0;
        let card = s.settings_card;
        for dx in (20..80).step_by(6) {
            let mut s = st();
            let c = commands(&frames(BIG, &mut s, None, Some(v), click_at(egui::pos2(card.max.x - dx as f32, y))));
            if !c.is_empty() {
                return c;
            }
        }
        vec![]
    }

    #[test]
    fn settings_window_fits_and_scrolls() {
        let v = view();
        for size in [BIG, SMALL] {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, size);
            let mut s = st();
            let shots = frames(size, &mut s, None, Some(&v), vec![vec![]; 3]);
            let card = s.settings_card;
            assert!(card.is_positive() && screen.contains_rect(card), "{size:?}: {card:?}");
            assert!(card.width() <= 760.0 && card.height() <= 520.0, "{card:?}");
            let last = shots.last().unwrap();
            for want in ["모양", "탭과 창", "테마", "밝기"] {
                assert!(last.visible(want).is_some(), "{size:?}: {want} 없음");
            }
        }
        // 작은 창: 맨 아래 단추는 처음에는 안 보이고, 내리면 보인다 (내용이 보이는 높이보다 길다)
        let mut s = st();
        let top = frames(SMALL, &mut s, None, Some(&v), vec![vec![]; 3]);
        assert!(top.last().unwrap().visible("기본값으로").is_none());
        let mut s = st();
        s.settings_scroll = Some(10_000.0);
        let bottom = frames(SMALL, &mut s, None, Some(&v), vec![vec![]; 3]);
        let b = bottom.last().unwrap().visible("기본값으로").expect("내리면 보인다");
        assert!(s.settings_card.contains_rect(b), "{b:?}");
    }

    #[test]
    fn look_controls_send_commands() {
        let v = view();
        let c = click_text(&v, Some(10_000.0), "둥글게");
        assert!(
            c.iter().any(|c| matches!(c, Command::SetStyle(s) if *s == Style { corners: Corners::Round, ..v.style })),
            "{c:?}"
        );
        let c = click_text(&v, Some(10_000.0), "끔");
        assert!(c.iter().any(|c| matches!(c, Command::SetStyle(s) if s.motion == Motion::Off)), "{c:?}");
        let c = click_text(&v, Some(10_000.0), "크게");
        assert!(c.iter().any(|c| matches!(c, Command::SetStyle(s) if s.text == TextSize::Large)), "{c:?}");
        let c = click_text(&v, None, "밝게");
        assert_eq!(c, [Command::SetMode(ModeChoice::Force(Mode::Light))]);
        let c = click_text(&v, None, "새벽");
        assert_eq!(c, [Command::Theme("dawn".into())]);
        let c = click_text(&v, None, "탭과 창");
        assert_eq!(c, [Command::OpenSettings(Some(SettingsPage::Tabs))]);
        let c = click_text(&v, Some(10_000.0), "테마 내보내기");
        assert_eq!(c, [Command::ThemeExport]);
        // "탭과 창"
        let tabs = SettingsView { page: SettingsPage::Tabs, ..view() };
        let c = click_text(&tabs, None, "상단");
        assert_eq!(c, [Command::SetLayout(TabLayout::Top)]);
        let c = click_text(&tabs, None, "오른쪽");
        assert_eq!(c, [Command::ToggleControlsSide]);
        let c = click_switch(&tabs, "글자를 고르면 검색 칩");
        assert_eq!(c, [Command::TogglePickChip]);
        let c = click_switch(&tabs, "끌어 놓아 검색");
        assert_eq!(c, [Command::ToggleDragSearch]);
        let c = click_switch(&tabs, "위험한 사이트 경고");
        assert_eq!(c, [Command::ToggleSafeBrowsing]);
    }

    /// 흐림 줄의 오른쪽 절반을 이곳저곳 누른 명령
    fn sweep_blur_row(v: &SettingsView) -> Vec<Command> {
        let mut s = st();
        let first = frames(BIG, &mut s, None, Some(v), vec![vec![], vec![]]);
        let name = first[1].visible("흐림").expect("흐림 줄");
        let card = s.settings_card;
        let y = name.max.y + 2.0;
        let mut all = vec![];
        let x0 = (name.max.x + card.max.x) / 2.0;
        for i in 0..12 {
            let x = x0 + (card.max.x - 8.0 - x0) * i as f32 / 11.0;
            let mut s = st();
            all.extend(commands(&frames(BIG, &mut s, None, Some(v), click_at(pos2(x, y)))));
        }
        all
    }

    #[test]
    fn glass_off_dims_blur_row() {
        // 유리가 켜져 있으면 흐림 막대를 누르면 값이 바뀐다 (시험이 헛돌지 않는지 확인)
        let on = sweep_blur_row(&view());
        assert!(on.iter().any(|c| matches!(c, Command::SetStyle(s) if s.blur != 24)), "{on:?}");
        let off = SettingsView { style: Style { glass: false, ..Style::DEFAULT }, ..view() };
        let c = sweep_blur_row(&off);
        assert!(!c.iter().any(|c| matches!(c, Command::SetStyle(_))), "{c:?}");
    }

    #[test]
    fn ai_preview_shows_apply_and_undo() {
        let v = SettingsView { ai: AiThemeState::Preview { name: "벚꽃".into() }, ..view() };
        let mut s = st();
        let shots = frames(BIG, &mut s, None, Some(&v), vec![vec![]; 2]);
        assert!(shots[1].visible("벚꽃 미리 보는 중").is_some());
        assert_eq!(click_text(&v, None, "적용"), [Command::AiThemeApply]);
        assert_eq!(click_text(&v, None, "되돌리기"), [Command::AiThemeUndo]);
        // AI가 꺼져 있으면 만들기 대신 설정 안내
        let off = SettingsView { ai_ready: false, ..view() };
        let mut s = st();
        let shots = frames(BIG, &mut s, None, Some(&off), vec![vec![]; 2]);
        assert!(shots[1].visible("AI 설정 열기").is_some());
    }

    #[test]
    fn esc_and_outside_click_close() {
        let v = view();
        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let mut s = st();
        let c = commands(&frames(BIG, &mut s, None, Some(&v), vec![vec![], vec![esc]]));
        assert_eq!(c, [Command::CloseSettings]);
        let mut s = st();
        let c = commands(&frames(BIG, &mut s, None, Some(&v), click_at(pos2(20.0, 780.0))));
        assert_eq!(c, [Command::CloseSettings]);
        // 창 안의 빈 곳은 닫지 않는다
        let mut s = st();
        frames(BIG, &mut s, None, Some(&v), vec![vec![]]);
        let inside = pos2(s.settings_card.min.x + 90.0, s.settings_card.max.y - 16.0);
        let mut s = st();
        let c = commands(&frames(BIG, &mut s, None, Some(&v), click_at(inside)));
        assert!(c.is_empty(), "{c:?}");
    }
}
