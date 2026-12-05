//! 사이트 패널과 로그인 카드 (`docs/plan.md` 5장).
//!
//! - 방패 버튼: 주소 옆. 이 페이지에서 막은 광고·추적 수를 작게 보여 준다. 누르면 사이트 패널
//! - 사이트 패널: 광고 차단(이 사이트), 다크 모드로 보기, 복사·선택 막기 풀기, 사용자 CSS, 저장된 로그인
//! - 로그인 카드: 로그인 폼을 보내면 "저장할까요?", 저장된 로그인이 있는 페이지면 "채우기"

use egui::{Align2, Color32, CornerRadius, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::chrome::{Action, ChromeState};
use crate::command::Command;
use crate::icons::{self, Icon};
use crate::tokens::{lerp, motion, radius};

/// 지금 페이지의 사이트 정보 (앱이 채운다)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SiteView {
    /// 호스트. 새 탭처럼 사이트가 없으면 빈 글
    pub host: String,
    /// 이 페이지에서 막은 요청 수
    pub blocked: u32,
    /// 광고 차단 전체 켬
    pub shield_enabled: bool,
    /// 이 사이트에서 차단이 켜져 있음
    pub shield_on_site: bool,
    /// 이 사이트에서 다크 모드인가 (실제로 적용되는 값)
    pub dark: bool,
    /// 웹 페이지 다크 모드 전체 설정
    pub web_dark: bool,
    /// 이 사이트만의 예외 (None이면 전체 설정을 따름)
    pub dark_override: Option<bool>,
    pub unlock: bool,
    pub css: String,
    /// "EasyList · EasyPrivacy" 같은 목록 설명
    pub lists: String,
    /// 이 사이트에 저장된 로그인 수
    pub logins: usize,
    /// 눌러서 숨긴 요소 수
    pub hidden: usize,
    /// 글꼴 ("original"·"sans"·"serif"·"mono")
    pub font: String,
    /// 색 돌리기 (0이면 원래 색)
    pub hue: u16,
}

/// 로그인을 저장할까요?
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveLogin {
    pub origin: String,
    pub username: String,
    /// 이미 같은 아이디가 있어 비밀번호만 바꾸는가
    pub update: bool,
}

/// 켬/끔 스위치 (36×20, 켜지면 강조색, 손잡이가 150ms 동안 움직인다)
pub(crate) fn switch(ui: &mut Ui, lk: &Look, r: Rect, on: bool, id: Id) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    let t = ui.ctx().animate_bool_with_time(id, on, 0.15);
    let p = ui.painter();
    p.rect_filled(r, 10.0_f32, lerp(lk.selected, lk.accent, t));
    let knob = pos2(lerp_f(r.min.x + 10.0, r.max.x - 10.0, t), r.center().y);
    p.circle_filled(knob, 7.0, if t > 0.5 { lk.on_accent } else { lk.text_dim });
    resp.clicked()
}

fn lerp_f(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 달 버튼: 웹 페이지 다크 모드 켬/끔. 누르면 true
pub(crate) fn moon_button(ui: &mut Ui, lk: &Look, r: Rect, on: bool) -> bool {
    let id = Id::unique(("eve-moon-btn", r.min.x as i32, r.min.y as i32));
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
    icons::paint(p, Rect::from_center_size(r.center(), vec2(16.0, 16.0)), Icon::Moon, color);
    let key = if cfg!(target_os = "macos") { "⌘⇧D" } else { "Ctrl+Shift+D" };
    let tip = if on {
        format!("웹 페이지 다크 모드 끄기 ({key})")
    } else {
        format!("웹 페이지 다크 모드 ({key})")
    };
    resp.on_hover_text(tip).clicked()
}

/// 방패 버튼. 막은 수가 있으면 작은 숫자. 누르면 true
pub(crate) fn shield_button(ui: &mut Ui, lk: &Look, r: Rect, blocked: u32, on: bool) -> bool {
    let id = Id::unique(("eve-shield-btn", r.min.x as i32, r.min.y as i32));
    let resp = ui.interact(r, id, Sense::click());
    let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), motion::color());
    let p = ui.painter();
    p.rect_filled(r, radius::control(), lerp(Color32::TRANSPARENT, lk.hover, h));
    let color = if on { lerp(lk.text_dim, lk.text, h) } else { lk.text_faint.gamma_multiply(0.7) };
    let ir = Rect::from_center_size(r.center() - vec2(if blocked > 0 { 5.0 } else { 0.0 }, 0.0), vec2(16.0, 16.0));
    icons::paint(p, ir, Icon::Shield, color);
    if on && blocked > 0 {
        let label = if blocked > 99 { "99+".to_string() } else { blocked.to_string() };
        p.text(
            pos2(ir.max.x + 1.0, r.center().y + 1.0),
            Align2::LEFT_CENTER,
            label,
            crate::tokens::font(10.0),
            lk.text_faint,
        );
    }
    let tip = if !on {
        "광고 차단 꺼짐".to_string()
    } else {
        format!("광고·추적 {blocked}개 막음 · 사이트 설정")
    };
    resp.on_hover_text(tip).clicked()
}

/// 사이트 패널
pub(crate) fn panel(ui: &mut Ui, lk: &Look, st: &mut ChromeState, s: &SiteView, out: &mut Vec<Action>) -> Option<Rect> {
    let screen = lk.screen;
    let w = 320.0f32.min(screen.width() - 32.0);
    let css_open = st.css_draft.is_some();
    let h = 492.0 + if css_open { 150.0 } else { 0.0 };
    let anchor = st.site_anchor;
    // 낮은 창에서는 위에 붙이고 휠로 넘긴다 (보이는 자리 밖의 줄은 잘린다)
    let (card, shown) =
        crate::fit::place(ui, screen, Id::unique("eve-site-scroll"), anchor.min.x, anchor.max.y + 8.0, w, h);
    let mut clip = crate::fit::clipped(ui, shown);
    let ui = &mut clip;
    let p = ui.painter().clone();
    lk.card(&p, card, radius::float(), Depth::Float);
    let _ = ui.interact(card, Id::unique("eve-site-card"), Sense::click());
    let pad = 16.0;
    let mut yy = card.min.y + pad;
    let title = if s.host.is_empty() { "이 페이지".to_string() } else { s.host.clone() };
    let tr = Rect::from_min_max(pos2(card.min.x + pad, yy), pos2(card.max.x - 44.0, yy + 20.0));
    p.with_clip_rect(tr).text(tr.min, Align2::LEFT_TOP, title, crate::tokens::font(14.0), lk.text);
    let close = Rect::from_min_size(pos2(card.max.x - 36.0, card.min.y + 10.0), vec2(26.0, 26.0));
    let cr = ui.interact(close, Id::unique("eve-site-close"), Sense::click());
    if cr.hovered() {
        p.rect_filled(close, 13.0_f32, lk.hover);
    }
    icons::paint(&p, close.shrink(7.0), Icon::Close, lk.text_dim);
    if cr.on_hover_text("닫기").clicked() {
        return None;
    }
    yy += 34.0;

    let row = |ui: &mut Ui, yy: f32, label: &str, detail: &str, on: bool, enabled: bool, key: &str| -> bool {
        let p = ui.painter().clone();
        p.text(
            pos2(card.min.x + pad, yy + 2.0),
            Align2::LEFT_TOP,
            label,
            crate::tokens::font(13.0),
            if enabled { lk.text } else { lk.text_faint },
        );
        if !detail.is_empty() {
            p.text(
                pos2(card.min.x + pad, yy + 20.0),
                Align2::LEFT_TOP,
                detail,
                crate::tokens::font(11.0),
                lk.text_faint,
            );
        }
        let sw = Rect::from_min_size(pos2(card.max.x - pad - 36.0, yy + 6.0), vec2(36.0, 20.0));
        enabled && switch(ui, lk, sw, on, Id::unique(("eve-site-sw", key)))
    };
    let shield_detail = if !s.shield_enabled {
        "광고 차단이 전체 꺼져 있습니다".to_string()
    } else if s.shield_on_site {
        format!("이 페이지에서 {}개 막음 · {}", s.blocked, s.lists)
    } else {
        "이 사이트에서는 막지 않습니다".to_string()
    };
    if row(
        ui,
        yy,
        "광고·추적 차단",
        &shield_detail,
        s.shield_enabled && s.shield_on_site,
        s.shield_enabled && !s.host.is_empty(),
        "shield",
    ) {
        out.push(Action::Command(Command::ToggleShieldSite));
    }
    yy += 48.0;
    let dark_detail = match s.dark_override {
        None => {
            if s.web_dark {
                "모든 사이트 다크 모드를 따름"
            } else {
                "모든 사이트 밝게를 따름"
            }
        }
        Some(true) => "이 사이트만 항상 어둡게",
        Some(false) => "이 사이트만 항상 밝게",
    };
    if row(ui, yy, "다크 모드", dark_detail, s.dark, !s.host.is_empty(), "dark") {
        out.push(Action::Command(Command::ToggleSiteDark));
    }
    yy += 48.0;
    if row(ui, yy, "복사·선택 막기 풀기", "글 복사·선택을 막은 사이트에서", s.unlock, !s.host.is_empty(), "unlock")
    {
        out.push(Action::Command(Command::ToggleSiteUnlock));
    }
    yy += 48.0;

    // 요소 숨기기: [고르기] (숨긴 것이 있으면 [모두 보이기]도)
    let on = !s.host.is_empty();
    p.text(
        pos2(card.min.x + pad, yy + 2.0),
        Align2::LEFT_TOP,
        "요소 숨기기",
        crate::tokens::font(13.0),
        if on { lk.text } else { lk.text_faint },
    );
    let detail = if s.hidden > 0 {
        format!("숨긴 요소 {}개", s.hidden)
    } else {
        "누른 부분을 이 사이트에서 숨깁니다".into()
    };
    p.text(pos2(card.min.x + pad, yy + 20.0), Align2::LEFT_TOP, detail, crate::tokens::font(11.0), lk.text_faint);
    let mut right = card.max.x - pad;
    if on && pill(ui, lk, &mut right, yy + 5.0, "고르기", true, "zap") {
        out.push(Action::Command(Command::ZapStart));
        return None;
    }
    if on && s.hidden > 0 && pill(ui, lk, &mut right, yy + 5.0, "모두 보이기", false, "unhide") {
        out.push(Action::Command(Command::UnhideAll));
    }
    yy += 48.0;

    // AI로 깔끔하게: 광고·팝업 같은 군더더기를 AI가 골라 미리 숨긴다
    p.text(
        pos2(card.min.x + pad, yy + 2.0),
        Align2::LEFT_TOP,
        "AI로 깔끔하게",
        crate::tokens::font(13.0),
        if on { lk.text } else { lk.text_faint },
    );
    p.text(
        pos2(card.min.x + pad, yy + 20.0),
        Align2::LEFT_TOP,
        "광고·팝업을 골라 미리 보여 줍니다",
        crate::tokens::font(11.0),
        lk.text_faint,
    );
    let mut right = card.max.x - pad;
    if on && pill(ui, lk, &mut right, yy + 5.0, "정리하기", false, "ai-clean") {
        out.push(Action::Command(Command::AiCleanSite));
        return None;
    }
    yy += 48.0;

    // 글꼴: 칩 4개 (지금 것은 강조)
    p.text(
        pos2(card.min.x + pad, yy + 8.0),
        Align2::LEFT_TOP,
        "글꼴",
        crate::tokens::font(13.0),
        if on { lk.text } else { lk.text_faint },
    );
    let mut right = card.max.x - pad;
    for (key, label) in FONTS.iter().rev() {
        if pill(ui, lk, &mut right, yy + 5.0, label, s.font == *key, key) && on && s.font != *key {
            out.push(Action::Command(Command::SetSiteFont((*key).to_string())));
        }
    }
    yy += 40.0;

    // 페이지 색: 견본 7개 (첫 것은 원래 색)
    p.text(
        pos2(card.min.x + pad, yy + 2.0),
        Align2::LEFT_TOP,
        "페이지 색",
        crate::tokens::font(13.0),
        if on { lk.text } else { lk.text_faint },
    );
    for (hue, r) in hue_swatches(card, yy) {
        let resp = ui.interact(r, Id::unique(("eve-site-hue", hue)), Sense::click());
        let c = r.center();
        let rad = r.width() / 2.0;
        if hue == 0 {
            p.circle_stroke(c, rad - 1.0, Stroke::new(1.5_f32, lk.text_faint));
            p.line_segment(
                [c + vec2(-rad * 0.55, rad * 0.55), c + vec2(rad * 0.55, -rad * 0.55)],
                Stroke::new(1.5_f32, lk.text_faint),
            );
        } else {
            p.circle_filled(c, rad - 1.0, swatch_color(hue));
        }
        if s.hue == hue {
            p.circle_stroke(c, rad + 2.0, Stroke::new(2.0_f32, lk.accent));
        } else if resp.hovered() {
            p.circle_stroke(c, rad + 2.0, Stroke::new(1.0_f32, lk.edge));
        }
        let tip = if hue == 0 { "원래 색".to_string() } else { format!("색 {hue}° 돌리기") };
        if resp.on_hover_text(tip).clicked() && on && s.hue != hue {
            out.push(Action::Command(Command::SetSiteHue(hue)));
        }
    }
    yy += 40.0;

    // 사용자 CSS: 접혀 있으면 한 줄, 펼치면 입력칸과 적용 버튼
    let css_row = Rect::from_min_size(pos2(card.min.x + 8.0, yy), vec2(w - 16.0, 30.0));
    let resp = ui.interact(css_row, Id::unique("eve-site-css-row"), Sense::click());
    if resp.hovered() {
        p.rect_filled(css_row, CornerRadius::same(radius::control()), lk.hover);
    }
    let label = if s.css.trim().is_empty() { "사용자 CSS 추가" } else { "사용자 CSS 고치기" };
    p.text(
        pos2(css_row.min.x + 8.0, css_row.center().y),
        Align2::LEFT_CENTER,
        label,
        crate::tokens::font(13.0),
        lk.text_dim,
    );
    icons::paint(
        &p,
        Rect::from_center_size(pos2(css_row.max.x - 14.0, css_row.center().y), vec2(14.0, 14.0)),
        if css_open { Icon::Collapse } else { Icon::Expand },
        lk.text_faint,
    );
    if resp.clicked() && !s.host.is_empty() {
        st.css_draft = if css_open { None } else { Some(s.css.clone()) };
    }
    yy += 34.0;
    if let Some(draft) = st.css_draft.as_mut() {
        let er = Rect::from_min_size(pos2(card.min.x + pad, yy), vec2(w - 2.0 * pad, 104.0));
        p.rect_filled(er, CornerRadius::same(radius::control()), lk.hover);
        p.rect_stroke(er, CornerRadius::same(radius::control()), Stroke::new(1.0_f32, lk.edge), StrokeKind::Inside);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(er.shrink(6.0)));
        child.add_sized(
            er.shrink(6.0).size(),
            egui::TextEdit::multiline(draft)
                .id(Id::unique("eve-site-css"))
                .frame(egui::Frame::NONE)
                .font(crate::tokens::mono(12.0))
                .text_color(lk.text)
                .hint_text("body { font-size: 18px }"),
        );
        let apply = Rect::from_min_size(pos2(card.max.x - pad - 64.0, er.max.y + 8.0), vec2(64.0, 28.0));
        let ar = ui.interact(apply, Id::unique("eve-site-css-apply"), Sense::click());
        p.rect_filled(apply, 14.0_f32, if ar.hovered() { lk.accent.gamma_multiply(0.85) } else { lk.accent });
        p.text(apply.center(), Align2::CENTER_CENTER, "적용", crate::tokens::font(12.0), lk.on_accent);
        if ar.clicked() {
            out.push(Action::Command(Command::SetSiteCss(draft.clone())));
            st.css_draft = None;
        }
    }

    // 아래: 저장된 로그인, 광고 차단 전체 켬/끔
    let by = card.max.y - 44.0;
    p.line_segment([pos2(card.min.x + 1.0, by - 6.0), pos2(card.max.x - 1.0, by - 6.0)], Stroke::new(1.0_f32, lk.edge));
    icons::paint(&p, Rect::from_min_size(pos2(card.min.x + pad, by + 8.0), vec2(14.0, 14.0)), Icon::Key, lk.text_faint);
    let logins = if s.logins == 0 {
        "저장된 로그인 없음".to_string()
    } else {
        format!("저장된 로그인 {}개", s.logins)
    };
    let lr = Rect::from_min_size(pos2(card.min.x + pad + 20.0, by + 4.0), vec2(140.0, 22.0));
    let lresp = ui.interact(lr, Id::unique("eve-site-logins"), Sense::click());
    p.text(
        pos2(lr.min.x, lr.center().y),
        Align2::LEFT_CENTER,
        logins,
        crate::tokens::font(12.0),
        if lresp.hovered() { lk.text } else { lk.text_dim },
    );
    if lresp.on_hover_text("팔레트에서 비밀번호 보기").clicked() {
        out.push(Action::Command(Command::ShowPasswords));
    }
    let g = p.layout_no_wrap(
        if s.shield_enabled { "광고 차단 전체 끄기" } else { "광고 차단 켜기" }.to_string(),
        crate::tokens::font(12.0),
        lk.text_dim,
    );
    let b = Rect::from_min_size(pos2(card.max.x - pad - g.size().x - 16.0, by + 3.0), vec2(g.size().x + 16.0, 24.0));
    let br = ui.interact(b, Id::unique("eve-site-shield-all"), Sense::click());
    p.rect_filled(b, 12.0_f32, if br.hovered() { lk.selected } else { lk.hover });
    p.galley(pos2(b.min.x + 8.0, b.center().y - g.size().y / 2.0), g, lk.text_dim);
    if br.clicked() {
        out.push(Action::Command(Command::ToggleShield));
    }
    Some(shown)
}

/// 글꼴 칩 (설정 키, 보이는 이름)
pub const FONTS: [(&str, &str); 4] = [("original", "원래"), ("sans", "고딕"), ("serif", "명조"), ("mono", "고정폭")];

/// 색 견본: 0은 원래 색, 나머지는 페이지 색을 돌리는 각도
pub const HUES: [u16; 7] = [0, 40, 90, 150, 200, 260, 320];

/// 색 줄(`yy`가 줄 위)의 견본 자리. 오른쪽 정렬
pub(crate) fn hue_swatches(card: Rect, yy: f32) -> Vec<(u16, Rect)> {
    let (d, gap, pad) = (22.0, 6.0, 16.0);
    let x0 = card.max.x - pad - HUES.len() as f32 * d - (HUES.len() - 1) as f32 * gap;
    HUES.iter()
        .enumerate()
        .map(|(i, h)| (*h, Rect::from_min_size(pos2(x0 + i as f32 * (d + gap), yy + 4.0), vec2(d, d))))
        .collect()
}

/// 견본 색: 파란색이 그만큼 돌면 보이는 색
fn swatch_color(hue: u16) -> Color32 {
    egui::ecolor::Hsva::new(((215 + hue as u32) % 360) as f32 / 360.0, 0.55, 0.85, 1.0).into()
}

/// 패널 줄 오른쪽의 작은 버튼. `right`에서 왼쪽으로 놓고 `right`를 옮긴다
pub(crate) fn pill(ui: &mut Ui, lk: &Look, right: &mut f32, y: f32, text: &str, primary: bool, key: &str) -> bool {
    let p = ui.painter().clone();
    let fg = if primary { lk.on_accent } else { lk.text_dim };
    let g = p.layout_no_wrap(text.to_string(), crate::tokens::font(12.0), fg);
    let r = Rect::from_min_size(pos2(*right - g.size().x - 20.0, y), vec2(g.size().x + 20.0, 24.0));
    *right = r.min.x - 6.0;
    let resp = ui.interact(r, Id::unique(("eve-site-pill", key)), Sense::click());
    let bg = match (primary, resp.hovered()) {
        (true, false) => lk.accent,
        (true, true) => lk.accent.gamma_multiply(0.85),
        (false, false) => lk.hover,
        (false, true) => lk.selected,
    };
    p.rect_filled(r, 12.0_f32, bg);
    p.galley(pos2(r.min.x + 10.0, r.center().y - g.size().y / 2.0), g, fg);
    resp.clicked()
}

/// 로그인 저장 카드 (페이지 오른쪽 위)
pub(crate) fn save_login_card(ui: &mut Ui, lk: &Look, page: Rect, s: &SaveLogin, out: &mut Vec<Action>) -> Rect {
    let w = 330.0f32.min(page.width() - 24.0);
    let card = Rect::from_min_size(pos2(page.max.x - w - 12.0, page.min.y + 12.0), vec2(w, 112.0));
    let p = ui.painter().clone();
    lk.card(&p, card, radius::float(), Depth::Float);
    let _ = ui.interact(card, Id::unique("eve-login-card"), Sense::click());
    icons::paint(&p, Rect::from_min_size(card.min + vec2(16.0, 16.0), vec2(16.0, 16.0)), Icon::Key, lk.accent);
    let title = if s.update { "비밀번호를 바꿔 저장할까요?" } else { "비밀번호를 저장할까요?" };
    p.text(card.min + vec2(40.0, 16.0), Align2::LEFT_TOP, title, crate::tokens::font(13.0), lk.text);
    let detail = format!("{} · {}", s.username, s.origin.split("://").nth(1).unwrap_or(&s.origin));
    let dr = Rect::from_min_max(card.min + vec2(40.0, 36.0), pos2(card.max.x - 12.0, card.min.y + 54.0));
    p.with_clip_rect(dr).text(dr.min, Align2::LEFT_TOP, detail, crate::tokens::font(11.0), lk.text_faint);
    let mut x = card.max.x - 12.0;
    for (label, primary, cmd) in [
        ("저장", true, Command::SaveLogin),
        ("안 함", false, Command::DismissLogin),
        ("이 사이트 안 함", false, Command::NeverSaveSite),
    ] {
        let g = p.layout_no_wrap(label.to_string(), crate::tokens::font(12.0), lk.text);
        let b = Rect::from_min_size(pos2(x - g.size().x - 24.0, card.max.y - 40.0), vec2(g.size().x + 24.0, 28.0));
        let r = ui.interact(b, Id::unique(("eve-login-btn", label)), Sense::click());
        let fill = if primary {
            lk.accent
        } else if r.hovered() {
            lk.selected
        } else {
            lk.hover
        };
        p.rect_filled(b, 14.0_f32, fill);
        p.galley(
            pos2(b.min.x + 12.0, b.center().y - g.size().y / 2.0),
            g,
            if primary { lk.on_accent } else { lk.text },
        );
        let r = if label == "이 사이트 안 함" {
            r.on_hover_text("이 사이트에서는 다시 묻지 않습니다")
        } else {
            r
        };
        if r.clicked() {
            out.push(Action::Command(cmd));
        }
        x = b.min.x - 8.0;
    }
    card
}

/// 로그인 칸 아래에 뜨는 추천 목록 (Chrome처럼 페이지 밖 UI: 고르기 전에는 페이지가 아이디를 모른다)
#[derive(Clone, Debug, PartialEq)]
pub struct LoginMenu {
    /// 포커스된 칸의 자리 (페이지 안 좌표, CSS 픽셀)
    pub field: Rect,
    /// 이 사이트에 저장된 아이디들
    pub users: Vec<String>,
    /// 새 비밀번호 칸이면 만들어 둔 강력한 비밀번호
    pub generated: Option<String>,
}

pub(crate) fn login_menu(ui: &mut Ui, lk: &Look, page: Rect, m: &LoginMenu, out: &mut Vec<Action>) -> Option<Rect> {
    let rows = m.users.len().min(5) + usize::from(m.generated.is_some());
    if rows == 0 {
        return None;
    }
    let row_h = 40.0;
    let w = m.field.width().max(280.0).min(page.width() - 16.0);
    let h = rows as f32 * row_h + 12.0 + 30.0;
    let mut x = page.min.x + m.field.min.x;
    let mut y = page.min.y + m.field.max.y + 4.0;
    // 페이지 밖으로 나가면 칸 위로 올린다
    if y + h > page.max.y - 4.0 {
        y = page.min.y + m.field.min.y - 4.0 - h;
    }
    x = x.clamp(page.min.x + 4.0, page.max.x - 4.0 - w);
    if y < page.min.y || page.min.y + m.field.max.y < page.min.y || m.field.min.y > page.height() {
        return None; // 칸이 화면 밖으로 스크롤됨
    }
    let card = Rect::from_min_size(pos2(x, y), vec2(w, h));
    let p = ui.painter().clone();
    lk.card(&p, card, 12, Depth::Float);
    let _ = ui.interact(card, Id::unique("eve-login-menu"), Sense::click());
    let mut yy = card.min.y + 6.0;
    let mut row = |ui: &mut Ui, key: usize, icon: Icon, title: &str, detail: &str| -> bool {
        let r = Rect::from_min_size(pos2(card.min.x + 6.0, yy), vec2(w - 12.0, row_h));
        yy += row_h;
        let resp = ui.interact(r, Id::unique(("eve-login-menu-row", key)), Sense::click());
        if resp.hovered() {
            p.rect_filled(r, CornerRadius::same(radius::control()), lk.selected);
        }
        icons::paint(
            &p,
            Rect::from_min_size(pos2(r.min.x + 10.0, r.center().y - 8.0), vec2(16.0, 16.0)),
            icon,
            lk.accent,
        );
        let tr = Rect::from_min_max(pos2(r.min.x + 36.0, r.min.y), pos2(r.max.x - 8.0, r.max.y));
        let pc = p.with_clip_rect(tr);
        pc.text(pos2(tr.min.x, r.center().y - 7.0), Align2::LEFT_CENTER, title, crate::tokens::font(13.0), lk.text);
        pc.text(
            pos2(tr.min.x, r.center().y + 9.0),
            Align2::LEFT_CENTER,
            detail,
            crate::tokens::font(11.0),
            lk.text_faint,
        );
        resp.clicked()
    };
    if let Some(pw) = &m.generated
        && row(ui, 999, Icon::Key, "강력한 비밀번호 사용", pw)
    {
        out.push(Action::Command(Command::UseGeneratedPassword));
    }
    for (i, u) in m.users.iter().take(5).enumerate() {
        if row(ui, i, Icon::Key, u, "••••••••  저장된 비밀번호로 채우기") {
            out.push(Action::Command(Command::FillLogin(i)));
        }
    }
    // 아래: 비밀번호 관리
    let fr = Rect::from_min_size(pos2(card.min.x + 6.0, card.max.y - 34.0), vec2(w - 12.0, 28.0));
    p.line_segment(
        [pos2(card.min.x + 1.0, fr.min.y - 2.0), pos2(card.max.x - 1.0, fr.min.y - 2.0)],
        Stroke::new(1.0_f32, lk.edge),
    );
    let resp = ui.interact(fr, Id::unique("eve-login-menu-manage"), Sense::click());
    p.text(
        pos2(fr.min.x + 10.0, fr.center().y),
        Align2::LEFT_CENTER,
        "비밀번호 관리…",
        crate::tokens::font(12.0),
        if resp.hovered() { lk.text } else { lk.text_dim },
    );
    let key = if cfg!(target_os = "macos") { "⌘⇧L 바로 채우기" } else { "Ctrl+Shift+L 바로 채우기" };
    p.text(pos2(fr.max.x - 8.0, fr.center().y), Align2::RIGHT_CENTER, key, crate::tokens::font(11.0), lk.text_faint);
    if resp.clicked() {
        out.push(Action::Command(Command::ShowPasswords));
    }
    Some(card)
}

/// 저장된 로그인으로 채우기 (페이지 오른쪽 위 작은 알약). 아이디가 여럿이면 아이디마다 하나씩 (최대 3개)
pub(crate) fn fill_chips(ui: &mut Ui, lk: &Look, page: Rect, users: &[String], out: &mut Vec<Action>) -> Vec<Rect> {
    let p = ui.painter().clone();
    let mut rects = Vec::new();
    for (i, u) in users.iter().take(3).enumerate() {
        let label = format!("{u} 로 로그인 채우기");
        let g = p.layout_no_wrap(label, crate::tokens::font(12.0), lk.text);
        let r = Rect::from_min_size(
            pos2(page.max.x - g.size().x - 52.0, page.min.y + 12.0 + i as f32 * 36.0),
            vec2(g.size().x + 40.0, 30.0),
        );
        let resp = ui.interact(r, Id::unique(("eve-fill-chip", i)), Sense::click());
        lk.card(&p, r, 15, Depth::Float);
        if resp.hovered() {
            p.rect_filled(r.shrink(1.0), 14.0_f32, lk.hover);
        }
        icons::paint(&p, Rect::from_min_size(r.min + vec2(12.0, 8.0), vec2(14.0, 14.0)), Icon::Key, lk.accent);
        p.galley(pos2(r.min.x + 32.0, r.center().y - g.size().y / 2.0), g, lk.text);
        if resp.on_hover_text("저장된 아이디와 비밀번호를 이 페이지에 넣습니다").clicked() {
            out.push(Action::Command(Command::FillLogin(i)));
        }
        rects.push(r);
    }
    rects
}
