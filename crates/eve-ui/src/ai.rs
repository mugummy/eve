//! AI 패널 (`docs/phase5.md`): 창 오른쪽에 붙어 페이지와 나란히 보인다.
//!
//! - 머리: ✦ AI 도우미 · 연결된 모델 · [새 대화] [설정] [닫기]
//! - 탭: 대화 | 확장
//! - 대화: 말풍선(내 말은 오른쪽), AI 답은 글로, 도구 실행은 작은 줄로. 확인이 필요한 동작은 입력칸 위 카드
//! - 확장: 원하는 기능을 쓰면 AI가 만든다 → 권한·코드를 검토하고 설치. 설치한 확장 켬/끔·삭제
//! - 연결이 안 되어 있으면 설정 카드부터

use egui::text::LayoutJob;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Id, Key, Layout, Modifiers, Rect, Sense, Stroke, StrokeKind,
    TextFormat, Ui, UiBuilder, pos2, vec2,
};

use crate::backdrop::{Depth, Look};
use crate::chrome::Action;
use crate::command::{AiChoice, AiSetup, Command};
use crate::icons::{self, Icon};
use crate::tokens::{lerp, radius};

/// 패널 폭
pub const PANEL_W: f32 = 372.0;

#[derive(Clone, Debug, PartialEq)]
pub enum ChatItem {
    User(String),
    Assistant(String),
    Tool { text: String, state: ToolState },
    Notice { text: String, error: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolState {
    Running,
    Done,
    Failed,
    Denied,
    /// 권한 설정 때문에 막힘
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermLevel {
    Info,
    Caution,
    Danger,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtView {
    pub name: String,
    pub description: String,
    pub sites: String,
    pub enabled: bool,
}

/// AI가 만든, 설치 전 확장
#[derive(Clone, Debug, PartialEq)]
pub struct ExtDraft {
    pub name: String,
    pub description: String,
    pub perms: Vec<(PermLevel, String)>,
    pub js: String,
    pub css: String,
    /// 브라우저 코드 (확장 실행기에서 돈다). 없으면 빈 글
    pub background: String,
    /// 새로 만들 때마다 바뀐다 (고치던 코드를 새 것으로 바꿀 때 쓴다)
    pub rev: u64,
}

/// 확인 카드
#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmView {
    pub title: String,
    pub detail: String,
    /// 개인정보·비밀번호·결제가 들어 있다 (빨갛게, 매번 묻기)
    pub sensitive: bool,
    /// "이 대화 동안 허용"을 보일지
    pub allow_session: bool,
}

/// 권한 설정 한 줄
#[derive(Clone, Debug, PartialEq)]
pub struct PermRow {
    pub key: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
    /// 0 허용, 1 묻기, 2 막기
    pub policy: u8,
    pub sensitive: bool,
}

/// 패널에 그릴 정보 (앱이 채운다)
pub struct AiView<'a> {
    /// 키(또는 로컬 서버)가 준비되었는가
    pub configured: bool,
    /// 머리에 보일 연결 설명 ("Claude Opus 5.5")
    pub provider: String,
    /// 지금 설정 (키는 비어 있다)
    pub setup: AiSetup,
    pub has_key: bool,
    pub items: &'a [ChatItem],
    /// 답을 받는 중
    pub busy: bool,
    /// 확인을 기다리는 동작
    pub confirm: Option<ConfirmView>,
    /// 권한 설정
    pub perms: &'a [PermRow],
    pub blocked_sites: &'a [String],
    pub mask: bool,
    /// 지금 사이트 (권한 설정의 "지금 사이트 막기")
    pub host: String,
    pub extensions: &'a [ExtView],
    pub draft: Option<&'a ExtDraft>,
    /// 확장을 만드는 중
    pub making: bool,
    pub ext_error: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiTab {
    #[default]
    Chat,
    Extensions,
}

/// 패널이 프레임 사이에 기억하는 것
#[derive(Default)]
pub struct AiUi {
    pub open: bool,
    pub tab: AiTab,
    input: String,
    ext_input: String,
    setup: Option<AiSetup>,
    /// 설정 화면의 탭: 0 연결, 1 권한
    settings_tab: u8,
    /// 다음 프레임에 권한 설정을 연다
    want_perms: bool,
    code_open: bool,
    /// 고치는 중인 확장 코드 (rev, js, css, 브라우저 코드)
    code: Option<(u64, String, String, String)>,
    focus_input: bool,
}

impl AiUi {
    /// 패널을 열고 입력칸에 커서를 둔다
    pub fn show(&mut self, tab: AiTab) {
        self.open = true;
        self.tab = tab;
        self.focus_input = true;
    }

    /// 패널을 열고 고른 글을 물을 준비를 한다 (보내지는 않는다)
    pub fn ask_about(&mut self, text: &str) {
        self.show(AiTab::Chat);
        self.input = format!("이 글에 대해: «{}»\n", text.trim());
    }

    /// 패널을 열고 권한 설정을 보여 준다
    pub fn show_permissions(&mut self) {
        self.open = true;
        self.want_perms = true;
    }
}

/// ✦ 버튼 (사이드바·레일·상단 줄). 패널이 열려 있으면 강조. 누르면 true
pub(crate) fn button(ui: &mut Ui, lk: &Look, r: Rect, open: bool) -> bool {
    let id = Id::unique(("eve-ai-toggle", r.min.x as i32, r.min.y as i32));
    let resp = ui.interact(r, id, Sense::click());
    let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), crate::tokens::motion::color());
    let t = ui.ctx().animate_bool_with_time(id.with("on"), open, crate::tokens::motion::short());
    let p = ui.painter();
    p.rect_filled(
        r,
        radius::control(),
        lerp(lerp(Color32::TRANSPARENT, lk.hover, h), lk.accent.gamma_multiply(0.22), t),
    );
    let color = lerp(lerp(lk.text_dim, lk.text, h), lk.accent, t);
    icons::paint(p, Rect::from_center_size(r.center(), vec2(16.0, 16.0)), Icon::Sparkle, color);
    let key = if cfg!(target_os = "macos") { "⌘J" } else { "Ctrl+J" };
    resp.on_hover_text(if open { format!("AI 도우미 닫기 ({key})") } else { format!("AI 도우미 ({key})") }).clicked()
}

fn danger(lk: &Look) -> Color32 {
    if lk.dark { Color32::from_rgb(0xF2, 0x6D, 0x6D) } else { Color32::from_rgb(0xC9, 0x2A, 0x2A) }
}

fn caution(lk: &Look) -> Color32 {
    if lk.dark { Color32::from_rgb(0xE8, 0xB0, 0x4A) } else { Color32::from_rgb(0xA8, 0x6A, 0x00) }
}

/// 작은 둥근 아이콘 버튼
fn icon_btn(ui: &mut Ui, lk: &Look, r: Rect, icon: Icon, tip: &str, key: &str) -> bool {
    let resp = ui.interact(r, Id::unique(("eve-ai-btn", key)), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(radius::control()), lk.hover);
    }
    icons::paint(
        ui.painter(),
        r.shrink((r.width() - 16.0) / 2.0),
        icon,
        if resp.hovered() { lk.text } else { lk.text_dim },
    );
    resp.on_hover_text(tip).clicked()
}

/// 글 버튼 (primary면 강조색)
pub(crate) fn text_btn(
    ui: &mut Ui,
    lk: &Look,
    right: egui::Pos2,
    label: &str,
    primary: bool,
    enabled: bool,
    key: &str,
) -> (bool, Rect) {
    let g = ui.painter().layout_no_wrap(label.to_string(), crate::tokens::font(12.5), lk.text);
    let r = Rect::from_min_max(pos2(right.x - g.size().x - 28.0, right.y), pos2(right.x, right.y + 30.0));
    let resp = ui.interact(r, Id::unique(("eve-ai-tbtn", key)), if enabled { Sense::click() } else { Sense::hover() });
    let fill = match (primary, enabled, resp.hovered()) {
        (true, true, h) => {
            if h {
                lk.accent.gamma_multiply(0.88)
            } else {
                lk.accent
            }
        }
        (true, false, _) => lk.accent.gamma_multiply(0.35),
        (false, _, true) if enabled => lk.selected,
        _ => lk.hover,
    };
    ui.painter().rect_filled(r, 15.0_f32, fill);
    let color = if primary {
        lk.on_accent
    } else if enabled {
        lk.text
    } else {
        lk.text_faint
    };
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, crate::tokens::font(12.5), color);
    (enabled && resp.clicked(), r)
}

/// 한 줄 입력칸
fn field(ui: &mut Ui, lk: &Look, r: Rect, text: &mut String, id: &str, hint: &str, password: bool) {
    ui.painter().rect_filled(r, CornerRadius::same(radius::control()), lk.hover);
    ui.painter().rect_stroke(
        r,
        CornerRadius::same(radius::control()),
        Stroke::new(1.0_f32, lk.edge),
        StrokeKind::Inside,
    );
    let inner = r.shrink2(vec2(10.0, 6.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    child.add_sized(
        inner.size(),
        egui::TextEdit::singleline(text)
            .id(Id::unique(("eve-ai-field", id)))
            .frame(egui::Frame::NONE)
            .password(password)
            .font(crate::tokens::font(13.0))
            .text_color(lk.text)
            .hint_text(hint),
    );
}

/// 둘 중 하나 고르기 (알약 모양)
fn segmented(ui: &mut Ui, lk: &Look, r: Rect, labels: &[&str], sel: usize, key: &str) -> Option<usize> {
    ui.painter().rect_filled(r, CornerRadius::same(radius::control()), lk.hover);
    let w = r.width() / labels.len() as f32;
    let mut out = None;
    for (i, l) in labels.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(r.min.x + w * i as f32, r.min.y), vec2(w, r.height())).shrink(3.0);
        let resp = ui.interact(cell, Id::unique(("eve-ai-seg", key, i)), Sense::click());
        if i == sel {
            lk.card(ui.painter(), cell, radius::control() - 2, Depth::Panel);
        } else if resp.hovered() {
            ui.painter().rect_filled(cell, CornerRadius::same(radius::control() - 2), lk.selected);
        }
        ui.painter().text(
            cell.center(),
            Align2::CENTER_CENTER,
            *l,
            crate::tokens::font(12.5),
            if i == sel { lk.text } else { lk.text_dim },
        );
        if resp.clicked() && i != sel {
            out = Some(i);
        }
    }
    out
}

/// 마크다운 조금: `# 제목`, `- 목록`, `**굵게**`, `` `코드` ``
fn md_job(text: &str, lk: &Look, width: f32) -> LayoutJob {
    let mut job =
        LayoutJob { wrap: egui::text::TextWrapping { max_width: width, ..Default::default() }, ..Default::default() };
    let base =
        |size: f32, color: Color32| TextFormat { font_id: crate::tokens::font(size), color, ..Default::default() };
    let mut in_code_block = false;
    for (n, raw) in text.lines().enumerate() {
        if n > 0 {
            job.append("\n", 0.0, base(13.5, lk.text));
        }
        if raw.trim_start().starts_with("```") {
            in_code_block = !in_code_block;
            continue;
        }
        if in_code_block {
            let mut f = base(12.5, lk.text);
            f.font_id = crate::tokens::mono(12.5);
            f.background = lk.hover;
            job.append(raw, 0.0, f);
            continue;
        }
        let (line, size, color) = if let Some(h) = raw.strip_prefix("### ").or_else(|| raw.strip_prefix("## ")) {
            (h.to_string(), 14.5, lk.text)
        } else if let Some(h) = raw.strip_prefix("# ") {
            (h.to_string(), 15.5, lk.text)
        } else if let Some(b) = raw.trim_start().strip_prefix("- ").or_else(|| raw.trim_start().strip_prefix("* ")) {
            let indent = raw.len() - raw.trim_start().len();
            (format!("{}• {b}", " ".repeat(indent)), 13.5, lk.text)
        } else {
            (raw.to_string(), 13.5, lk.text)
        };
        // **굵게**와 `코드` 나누기
        let mut bold = false;
        let mut rest = line.as_str();
        while !rest.is_empty() {
            let next_b = rest.find("**");
            let next_c = rest.find('`');
            match (next_b, next_c) {
                (Some(b), c) if c.is_none_or(|c| b < c) => {
                    let mut f = base(size, color);
                    if bold {
                        f.color = lk.text;
                        f.font_id = FontId::new(size, egui::FontFamily::Proportional);
                        f.underline = Stroke::NONE;
                    }
                    push_seg(&mut job, &rest[..b], f, bold, lk);
                    bold = !bold;
                    rest = &rest[b + 2..];
                }
                (_, Some(c)) => {
                    push_seg(&mut job, &rest[..c], base(size, color), bold, lk);
                    let after = &rest[c + 1..];
                    let end = after.find('`').unwrap_or(after.len());
                    let mut f = base(size - 1.0, lk.text);
                    f.font_id = crate::tokens::mono(size - 1.0);
                    f.background = lk.hover;
                    job.append(&after[..end], 0.0, f);
                    rest = if end < after.len() { &after[end + 1..] } else { "" };
                }
                _ => {
                    push_seg(&mut job, rest, base(size, color), bold, lk);
                    rest = "";
                }
            }
        }
    }
    job
}

/// 굵은 글은 글꼴에 굵은 모양이 없을 수 있어 강조색을 살짝 섞어 구분한다
fn push_seg(job: &mut LayoutJob, s: &str, mut f: TextFormat, bold: bool, lk: &Look) {
    if s.is_empty() {
        return;
    }
    if bold {
        f.color = lerp(lk.text, lk.accent, 0.35);
    }
    job.append(s, 0.0, f);
}

/// 패널을 그린다. 바깥으로 낼 일은 `out`에
pub(crate) fn panel(ui: &mut Ui, lk: &Look, st: &mut AiUi, v: &AiView, rect: Rect, out: &mut Vec<Action>) {
    let p = ui.painter().clone();
    lk.card(&p, rect, radius::panel(), Depth::Panel);
    let _ = ui.interact(rect, Id::unique("eve-ai-panel"), Sense::click());
    let pad = 14.0;

    // 머리
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), 52.0));
    icons::paint(
        &p,
        Rect::from_min_size(pos2(head.min.x + pad, head.min.y + 13.0), vec2(18.0, 18.0)),
        Icon::Sparkle,
        lk.accent,
    );
    p.text(
        pos2(head.min.x + pad + 26.0, head.min.y + 11.0),
        Align2::LEFT_TOP,
        "AI 도우미",
        crate::tokens::font(14.0),
        lk.text,
    );
    let sub = if v.configured { v.provider.clone() } else { "연결 안 됨".into() };
    let sub_r = Rect::from_min_max(
        pos2(head.min.x + pad + 26.0, head.min.y + 30.0),
        pos2(head.max.x - 110.0, head.min.y + 46.0),
    );
    p.with_clip_rect(sub_r).text(sub_r.min, Align2::LEFT_TOP, sub, crate::tokens::font(11.0), lk.text_faint);
    let mut bx = head.max.x - 8.0 - 30.0;
    let btn = |x: f32| Rect::from_min_size(pos2(x, head.min.y + 11.0), vec2(30.0, 30.0));
    if icon_btn(ui, lk, btn(bx), Icon::Close, "닫기 (Ctrl+J)", "close") {
        out.push(Action::Command(Command::ToggleAiPanel));
    }
    bx -= 32.0;
    if icon_btn(ui, lk, btn(bx), Icon::Gear, "AI 설정 (연결·권한)", "gear") {
        st.setup = if st.setup.is_some() { None } else { Some(v.setup.clone()) };
    }
    if st.want_perms {
        st.want_perms = false;
        st.setup = Some(v.setup.clone());
        st.settings_tab = 1;
    }
    bx -= 32.0;
    if v.configured && st.tab == AiTab::Chat && icon_btn(ui, lk, btn(bx), Icon::Edit, "새 대화", "new") {
        out.push(Action::Command(Command::AiNewChat));
        st.focus_input = true;
    }

    let body_top = head.max.y;
    if !v.configured || st.setup.is_some() {
        if st.setup.is_none() {
            st.setup = Some(v.setup.clone());
        }
        // 설정: [연결 | 권한]
        let tabs = Rect::from_min_size(pos2(rect.min.x + pad, body_top), vec2(rect.width() - 2.0 * pad, 32.0));
        if let Some(i) = segmented(ui, lk, tabs, &["연결", "권한"], st.settings_tab as usize, "settings-tab") {
            st.settings_tab = i as u8;
        }
        let body = Rect::from_min_max(pos2(rect.min.x, tabs.max.y + 6.0), rect.max);
        if st.settings_tab == 1 {
            perms_view(ui, lk, st, v, body, out);
        } else {
            setup_view(ui, lk, st, v, body, out);
        }
        return;
    }

    // 탭
    let tabs = Rect::from_min_size(pos2(rect.min.x + pad, body_top), vec2(rect.width() - 2.0 * pad, 32.0));
    let ext_label =
        if v.extensions.is_empty() { "확장".to_string() } else { format!("확장 {}", v.extensions.len()) };
    let sel = if st.tab == AiTab::Chat { 0 } else { 1 };
    if let Some(i) = segmented(ui, lk, tabs, &["대화", &ext_label], sel, "tab") {
        st.tab = if i == 0 { AiTab::Chat } else { AiTab::Extensions };
        st.focus_input = true;
    }
    let body = Rect::from_min_max(pos2(rect.min.x, tabs.max.y + 8.0), rect.max);
    match st.tab {
        AiTab::Chat => chat_view(ui, lk, st, v, body, out),
        AiTab::Extensions => ext_view(ui, lk, st, v, body, out),
    }
}

fn chat_view(ui: &mut Ui, lk: &Look, st: &mut AiUi, v: &AiView, body: Rect, out: &mut Vec<Action>) {
    let pad = 14.0;
    let p = ui.painter().clone();
    // 입력칸 (아래)
    let lines = st.input.lines().count().clamp(1, 6) as f32 + if st.input.ends_with('\n') { 1.0 } else { 0.0 };
    let input_h = (lines.min(6.0) * 19.0 + 22.0).max(46.0);
    let input = Rect::from_min_max(
        pos2(body.min.x + pad, body.max.y - pad - input_h),
        pos2(body.max.x - pad, body.max.y - pad),
    );
    // 확인 카드 (입력칸 위)
    let mut list_bottom = input.min.y - 10.0;
    if let Some(c) = &v.confirm {
        let w = input.width();
        let tint = if c.sensitive { danger(lk) } else { caution(lk) };
        let detail_g = p.layout(c.detail.clone(), crate::tokens::font(12.0), lk.text_dim, w - 28.0);
        let h = 44.0 + detail_g.size().y + 48.0;
        let card = Rect::from_min_size(pos2(input.min.x, input.min.y - 10.0 - h), vec2(w, h));
        p.rect_filled(card, CornerRadius::same(12), lerp(lk.float, tint, if c.sensitive { 0.16 } else { 0.10 }));
        p.rect_stroke(
            card,
            CornerRadius::same(12),
            Stroke::new(1.0_f32, tint.gamma_multiply(0.75)),
            StrokeKind::Inside,
        );
        icons::paint(
            &p,
            Rect::from_min_size(card.min + vec2(14.0, 14.0), vec2(16.0, 16.0)),
            if c.sensitive { Icon::Key } else { Icon::Shield },
            tint,
        );
        let title_r = Rect::from_min_max(card.min + vec2(38.0, 12.0), pos2(card.max.x - 76.0, card.min.y + 32.0));
        p.with_clip_rect(title_r).text(title_r.min, Align2::LEFT_TOP, &c.title, crate::tokens::font(13.0), lk.text);
        // 오른쪽 위: 권한 설정으로
        let link = Rect::from_min_size(pos2(card.max.x - 70.0, card.min.y + 10.0), vec2(60.0, 20.0));
        let lr = ui.interact(link, Id::unique("eve-ai-confirm-perm"), Sense::click());
        p.text(
            link.right_center(),
            Align2::RIGHT_CENTER,
            "권한 설정",
            crate::tokens::font(11.5),
            if lr.hovered() { lk.text } else { lk.accent },
        );
        if lr.on_hover_text("AI가 할 수 있는 일 정하기").clicked() {
            st.setup = Some(v.setup.clone());
            st.settings_tab = 1;
        }
        p.galley(card.min + vec2(14.0, 40.0), detail_g, lk.text_dim);
        // 버튼: [거절] [대화 동안 허용] [이번만 허용]
        let right = pos2(card.max.x - 12.0, card.max.y - 42.0);
        let mut choice = None;
        let (once, r) = text_btn(ui, lk, right, "이번만 허용", true, true, "allow-once");
        if once {
            choice = Some(AiChoice::Once);
        }
        let mut x = r.min.x - 8.0;
        if c.allow_session {
            let (sess, r2) = text_btn(ui, lk, pos2(x, right.y), "대화 동안 허용", false, true, "allow-session");
            if sess {
                choice = Some(AiChoice::Session);
            }
            x = r2.min.x - 8.0;
        }
        let (deny, _) = text_btn(ui, lk, pos2(x, right.y), "거절", false, true, "deny");
        if deny {
            choice = Some(AiChoice::Deny);
        }
        // 고른 뒤에는 입력칸으로 (이어서 말할 수 있게)
        if let Some(ch) = choice {
            out.push(Action::Command(Command::AiConfirm(ch)));
            st.focus_input = true;
        }
        list_bottom = card.min.y - 8.0;
    }

    // 대화 목록
    let list = Rect::from_min_max(pos2(body.min.x + 4.0, body.min.y), pos2(body.max.x - 4.0, list_bottom));
    if v.items.is_empty() {
        empty_chat(ui, lk, st, list, out);
    } else {
        let mut child = ui.new_child(UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
        egui::ScrollArea::vertical().id_salt("eve-ai-chat").auto_shrink([false, false]).stick_to_bottom(true).show(
            &mut child,
            |ui| {
                ui.add_space(4.0);
                let w = ui.available_width() - 20.0;
                for (i, it) in v.items.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            item(ui, lk, it, w, i);
                        });
                    });
                    ui.add_space(8.0);
                }
                let streaming = matches!(v.items.last(), Some(ChatItem::Assistant(_)));
                if v.busy && v.confirm.is_none() && !streaming {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.add(egui::Spinner::new().size(13.0).color(lk.text_faint));
                        ui.label(egui::RichText::new("생각 중…").size(12.0).color(lk.text_faint));
                    });
                }
                ui.add_space(6.0);
            },
        );
    }

    // 입력칸
    p.rect_filled(input, CornerRadius::same(14), lk.hover);
    p.rect_stroke(input, CornerRadius::same(14), Stroke::new(1.0_f32, lk.edge), StrokeKind::Inside);
    let send_r = Rect::from_min_size(pos2(input.max.x - 38.0, input.max.y - 38.0), vec2(30.0, 30.0));
    let edit_r = Rect::from_min_max(input.min + vec2(12.0, 11.0), pos2(send_r.min.x - 6.0, input.max.y - 9.0));
    let id = Id::unique("eve-ai-input");
    let has_focus = ui.memory(|m| m.has_focus(id));
    // Enter는 보내기, Shift+Enter는 줄 바꿈
    let enter = has_focus && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    let mut child = ui.new_child(UiBuilder::new().max_rect(edit_r));
    let resp = child.add_sized(
        edit_r.size(),
        egui::TextEdit::multiline(&mut st.input)
            .id(id)
            .frame(egui::Frame::NONE)
            .desired_rows(1)
            .font(crate::tokens::font(13.5))
            .text_color(lk.text)
            .hint_text(if v.confirm.is_some() {
                "위 동작을 허용할지 골라 주세요"
            } else if v.busy {
                "답을 받는 중…"
            } else {
                "무엇이든 물어보세요 · Enter 보내기"
            }),
    );
    if st.focus_input {
        resp.request_focus();
        st.focus_input = false;
    }
    let can_send = !v.busy && !st.input.trim().is_empty();
    let sresp = ui.interact(send_r, Id::unique("eve-ai-send"), Sense::click());
    let (fill, icon, color) = if v.busy {
        (if sresp.hovered() { lk.selected } else { lk.float }, Icon::Stop, lk.text)
    } else if can_send {
        (if sresp.hovered() { lk.accent.gamma_multiply(0.88) } else { lk.accent }, Icon::Send, lk.on_accent)
    } else {
        (lk.selected, Icon::Send, lk.text_faint)
    };
    p.circle_filled(send_r.center(), 15.0, fill);
    icons::paint(&p, send_r.shrink(8.0), icon, color);
    let sresp = sresp.on_hover_text(if v.busy { "멈추기" } else { "보내기 (Enter)" });
    if v.busy && sresp.clicked() {
        out.push(Action::Command(Command::AiStop));
    } else if can_send && (sresp.clicked() || enter) {
        out.push(Action::Command(Command::AiAsk(st.input.trim().to_string())));
        st.input.clear();
        st.focus_input = true;
    }
}

fn empty_chat(ui: &mut Ui, lk: &Look, st: &mut AiUi, list: Rect, out: &mut Vec<Action>) {
    let p = ui.painter().clone();
    let c = pos2(list.center().x, list.min.y + list.height() * 0.30);
    icons::paint(&p, Rect::from_center_size(c, vec2(30.0, 30.0)), Icon::Sparkle, lk.accent);
    p.text(c + vec2(0.0, 30.0), Align2::CENTER_TOP, "무엇을 도와드릴까요?", crate::tokens::font(15.0), lk.text);
    p.text(
        c + vec2(0.0, 54.0),
        Align2::CENTER_TOP,
        "지금 페이지를 읽고, 요약하고, 대신 눌러 드려요",
        crate::tokens::font(12.0),
        lk.text_faint,
    );
    let suggestions = [
        ("이 페이지를 세 줄로 요약해 줘", None),
        ("이 페이지에서 중요한 링크를 찾아 줘", None),
        ("확장 만들기…", Some(())),
    ];
    let mut y = c.y + 88.0;
    let w = (list.width() - 40.0).min(300.0);
    for (i, (s, ext)) in suggestions.iter().enumerate() {
        let r = Rect::from_min_size(pos2(c.x - w / 2.0, y), vec2(w, 34.0));
        let resp = ui.interact(r, Id::unique(("eve-ai-suggest", i)), Sense::click());
        p.rect_filled(r, 17.0_f32, if resp.hovered() { lk.selected } else { lk.hover });
        icons::paint(
            &p,
            Rect::from_min_size(pos2(r.min.x + 12.0, r.center().y - 7.0), vec2(14.0, 14.0)),
            if ext.is_some() { Icon::Puzzle } else { Icon::Sparkle },
            lk.text_faint,
        );
        p.text(pos2(r.min.x + 34.0, r.center().y), Align2::LEFT_CENTER, *s, crate::tokens::font(12.5), lk.text_dim);
        if resp.clicked() {
            if ext.is_some() {
                st.tab = AiTab::Extensions;
                st.focus_input = true;
            } else {
                out.push(Action::Command(Command::AiAsk(s.to_string())));
                st.focus_input = true;
            }
        }
        y += 42.0;
    }
}

fn item(ui: &mut Ui, lk: &Look, it: &ChatItem, w: f32, i: usize) {
    match it {
        ChatItem::User(t) => {
            let g = ui.painter().layout(t.clone(), crate::tokens::font(13.5), lk.text, w * 0.82 - 24.0);
            let size = g.size() + vec2(24.0, 16.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, size.y), Sense::hover());
            let b = Rect::from_min_size(pos2(r.max.x - size.x, r.min.y), size);
            ui.painter().rect_filled(
                b,
                CornerRadius { nw: 14, ne: 14, sw: 14, se: 4 },
                lerp(lk.hover, lk.accent, 0.22),
            );
            ui.painter().galley(b.min + vec2(12.0, 8.0), g, lk.text);
        }
        ChatItem::Assistant(t) => {
            let job = md_job(t, lk, w);
            ui.add(egui::Label::new(job).selectable(true).wrap());
        }
        ChatItem::Tool { text, state } => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                match state {
                    ToolState::Running => {
                        egui::Spinner::new().size(11.0).color(lk.text_faint).paint_at(ui, r.shrink(1.0));
                    }
                    ToolState::Done => {
                        ui.painter().circle_filled(r.center(), 3.5, lk.accent);
                    }
                    ToolState::Failed => {
                        ui.painter().circle_filled(r.center(), 3.5, danger(lk));
                    }
                    ToolState::Denied => {
                        ui.painter().circle_stroke(r.center(), 3.5, Stroke::new(1.2_f32, lk.text_faint));
                    }
                    ToolState::Blocked => {
                        ui.painter().circle_stroke(r.center(), 3.5, Stroke::new(1.4_f32, danger(lk)));
                    }
                }
                let suffix = match state {
                    ToolState::Denied => " · 거절함",
                    ToolState::Blocked => " · 권한 설정으로 막힘",
                    ToolState::Failed => " · 실패",
                    _ => "",
                };
                ui.add(
                    egui::Label::new(egui::RichText::new(format!("{text}{suffix}")).size(12.0).color(lk.text_faint))
                        .truncate(),
                )
                .on_hover_text(text);
            });
        }
        ChatItem::Notice { text, error } => {
            let color = if *error { danger(lk) } else { lk.text_dim };
            let g = ui.painter().layout(text.clone(), crate::tokens::font(12.0), color, w - 20.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 14.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(radius::control()), lerp(lk.hover, color, 0.08));
            ui.painter().line_segment(
                [pos2(r.min.x + 1.0, r.min.y + 5.0), pos2(r.min.x + 1.0, r.max.y - 5.0)],
                Stroke::new(2.0_f32, color),
            );
            ui.painter().galley(r.min + vec2(10.0, 7.0), g, color);
            let _ = i;
        }
    }
}

fn setup_view(ui: &mut Ui, lk: &Look, st: &mut AiUi, v: &AiView, body: Rect, out: &mut Vec<Action>) {
    let pad = 16.0;
    let p = ui.painter().clone();
    let Some(s) = st.setup.as_mut() else { return };
    let x0 = body.min.x + pad;
    let w = body.width() - 2.0 * pad;
    let mut y = body.min.y + 4.0;
    p.text(pos2(x0, y), Align2::LEFT_TOP, "AI 연결", crate::tokens::font(15.0), lk.text);
    y += 24.0;
    let intro = p.layout(
        "쓸 AI를 고르세요. 로컬 LLM(Ollama 등)은 키 없이 쓸 수 있고, 쓸 때만 메모리에 올라갑니다.".to_string(),
        crate::tokens::font(12.0),
        lk.text_dim,
        w,
    );
    let ih = intro.size().y;
    p.galley(pos2(x0, y), intro, lk.text_dim);
    y += ih + 14.0;

    let claude = s.kind == "claude";
    if let Some(i) = segmented(
        ui,
        lk,
        Rect::from_min_size(pos2(x0, y), vec2(w, 34.0)),
        &["Claude", "OpenAI 호환 · 로컬"],
        if claude { 0 } else { 1 },
        "kind",
    ) {
        if i == 0 {
            *s = AiSetup {
                kind: "claude".into(),
                model: "claude-opus-5-5".into(),
                base_url: "https://api.anthropic.com".into(),
                effort: "medium".into(),
                key: String::new(),
            };
        } else {
            *s = AiSetup {
                kind: "openai".into(),
                model: "llama3.2".into(),
                base_url: "http://localhost:11434/v1".into(),
                effort: "medium".into(),
                key: String::new(),
            };
        }
    }
    y += 46.0;
    let label = |y: f32, t: &str| {
        p.text(pos2(x0, y), Align2::LEFT_TOP, t, crate::tokens::font(12.0), lk.text_dim);
    };
    if s.kind == "claude" {
        label(y, "모델");
        y += 20.0;
        let models = [
            ("claude-opus-5-5", "Opus 5.5", "가장 똑똑함 · 기본"),
            ("claude-sonnet-5-5", "Sonnet 5.5", "빠르고 균형 잡힘"),
            ("claude-haiku-5-5", "Haiku 5.5", "가장 빠르고 저렴함"),
        ];
        for (id, name, detail) in models {
            let r = Rect::from_min_size(pos2(x0, y), vec2(w, 34.0));
            let resp = ui.interact(r, Id::unique(("eve-ai-model", id)), Sense::click());
            let on = s.model == id;
            if on || resp.hovered() {
                p.rect_filled(r, CornerRadius::same(radius::control()), if on { lk.selected } else { lk.hover });
            }
            let dot = pos2(r.min.x + 16.0, r.center().y);
            p.circle_stroke(dot, 6.0, Stroke::new(1.5_f32, if on { lk.accent } else { lk.text_faint }));
            if on {
                p.circle_filled(dot, 3.2, lk.accent);
            }
            p.text(pos2(r.min.x + 32.0, r.center().y), Align2::LEFT_CENTER, name, crate::tokens::font(13.0), lk.text);
            p.text(
                pos2(r.max.x - 10.0, r.center().y),
                Align2::RIGHT_CENTER,
                detail,
                crate::tokens::font(11.5),
                lk.text_faint,
            );
            if resp.clicked() {
                s.model = id.into();
            }
            y += 36.0;
        }
        y += 6.0;
        label(y, "생각 깊이");
        y += 20.0;
        let efforts = ["low", "medium", "high"];
        let sel = efforts.iter().position(|e| *e == s.effort).unwrap_or(1);
        if let Some(i) = segmented(
            ui,
            lk,
            Rect::from_min_size(pos2(x0, y), vec2(w, 32.0)),
            &["빠르게", "보통", "깊게"],
            sel,
            "effort",
        ) {
            s.effort = efforts[i].into();
        }
        y += 44.0;
        label(y, "API 키");
        y += 20.0;
        let hint = if v.has_key && v.setup.kind == "claude" {
            "저장된 키 있음 · 바꾸려면 새 키"
        } else {
            "sk-ant-…"
        };
        field(ui, lk, Rect::from_min_size(pos2(x0, y), vec2(w, 34.0)), &mut s.key, "key", hint, true);
        y += 42.0;
        p.text(
            pos2(x0, y),
            Align2::LEFT_TOP,
            "키는 console.anthropic.com에서 만들 수 있습니다",
            crate::tokens::font(11.0),
            lk.text_faint,
        );
        y += 18.0;
    } else {
        label(y, "서버 주소");
        y += 20.0;
        field(
            ui,
            lk,
            Rect::from_min_size(pos2(x0, y), vec2(w, 34.0)),
            &mut s.base_url,
            "base",
            "http://localhost:11434/v1",
            false,
        );
        y += 46.0;
        label(y, "모델 이름");
        y += 20.0;
        field(ui, lk, Rect::from_min_size(pos2(x0, y), vec2(w, 34.0)), &mut s.model, "model", "llama3.2", false);
        y += 46.0;
        label(y, "API 키 (로컬 서버는 비워 두세요)");
        y += 20.0;
        let hint = if v.has_key && v.setup.kind == "openai" { "저장된 키 있음" } else { "선택" };
        field(ui, lk, Rect::from_min_size(pos2(x0, y), vec2(w, 34.0)), &mut s.key, "okey", hint, true);
        y += 42.0;
        let tip = p.layout(
            "Ollama: 'ollama pull llama3.2'로 모델을 받은 뒤 그대로 쓰면 됩니다. 도구를 쓰는 모델(llama3.1 이상, qwen2.5 등)이어야 브라우저 조작이 됩니다."
                .to_string(),
            crate::tokens::font(11.0),
            lk.text_faint,
            w,
        );
        let th = tip.size().y;
        p.galley(pos2(x0, y), tip, lk.text_faint);
        y += th + 6.0;
    }
    let _ = y;

    // 아래: 보관 안내 + 버튼
    let by = body.max.y - pad - 30.0;
    icons::paint(&p, Rect::from_min_size(pos2(x0, by - 30.0), vec2(13.0, 13.0)), Icon::Key, lk.text_faint);
    p.text(
        pos2(x0 + 18.0, by - 30.0),
        Align2::LEFT_TOP,
        "키는 비밀번호 보관함에 암호화해 저장합니다",
        crate::tokens::font(11.0),
        lk.text_faint,
    );
    let needs_key = s.kind == "claude" && s.key.trim().is_empty() && !(v.has_key && v.setup.kind == "claude");
    let ok = !s.model.trim().is_empty() && !s.base_url.trim().is_empty() && !needs_key;
    let (save, r) = text_btn(ui, lk, pos2(body.max.x - pad, by), "저장", true, ok, "save");
    if save {
        out.push(Action::Command(Command::AiSetup(s.clone())));
        st.setup = None;
        st.focus_input = true;
        return;
    }
    if v.configured {
        let (cancel, _) = text_btn(ui, lk, pos2(r.min.x - 8.0, by), "취소", false, true, "cancel");
        if cancel {
            st.setup = None;
        }
    }
}

/// 허용·묻기·막기 고르기 (민감한 것은 허용을 고를 수 없다). 바뀌었으면 새 값
fn policy_pick(ui: &mut Ui, lk: &Look, r: Rect, sel: u8, sensitive: bool, key: &str) -> Option<u8> {
    let p = ui.painter().clone();
    p.rect_filled(r, CornerRadius::same(radius::control()), lk.hover);
    let labels = ["허용", "묻기", "막기"];
    let w = r.width() / 3.0;
    let mut out = None;
    for (i, l) in labels.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(r.min.x + w * i as f32, r.min.y), vec2(w, r.height())).shrink(2.0);
        let locked = sensitive && i == 0;
        let resp = ui.interact(
            cell,
            Id::unique(("eve-ai-perm", key, i)),
            if locked { Sense::hover() } else { Sense::click() },
        );
        let on = sel as usize == i;
        if on {
            let c = match i {
                0 => lk.accent,
                1 => caution(lk),
                _ => danger(lk),
            };
            p.rect_filled(cell, CornerRadius::same(radius::control() - 2), lerp(lk.float, c, 0.35));
        } else if resp.hovered() && !locked {
            p.rect_filled(cell, CornerRadius::same(radius::control() - 2), lk.selected);
        }
        let color = if locked {
            lk.text_faint.gamma_multiply(0.6)
        } else if on {
            lk.text
        } else {
            lk.text_dim
        };
        p.text(cell.center(), Align2::CENTER_CENTER, *l, crate::tokens::font(12.0), color);
        if locked {
            resp.on_hover_text("민감한 항목은 늘 허용할 수 없습니다 (매번 묻거나 막기)");
        } else if resp.clicked() && !on {
            out = Some(i as u8);
        }
    }
    out
}

/// 권한 설정: 동작 종류마다 허용·묻기·막기, AI를 쓰지 않을 사이트, 개인정보 가리기
fn perms_view(ui: &mut Ui, lk: &Look, _st: &mut AiUi, v: &AiView, body: Rect, out: &mut Vec<Action>) {
    let area = Rect::from_min_max(pos2(body.min.x + 4.0, body.min.y), pos2(body.max.x - 4.0, body.max.y - 8.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt("eve-ai-perms").auto_shrink([false, false]).show(&mut child, |ui| {
        let w = ui.available_width() - 20.0;
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "AI가 브라우저에서 할 수 있는 일을 정합니다. 개인정보·비밀번호·결제는 늘 묻거나 막습니다.",
                        )
                        .size(12.0)
                        .color(lk.text_dim),
                    )
                    .wrap(),
                );
                ui.add_space(8.0);
                let mut last_sensitive = false;
                for row in v.perms {
                    if row.sensitive && !last_sensitive {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("민감한 정보").size(11.5).color(danger(lk)));
                        ui.add_space(2.0);
                    }
                    last_sensitive = row.sensitive;
                    let (r, _) = ui.allocate_exact_size(vec2(w, 50.0), Sense::hover());
                    let p = ui.painter().clone();
                    let pick = Rect::from_min_size(pos2(r.max.x - 138.0, r.min.y + 9.0), vec2(138.0, 28.0));
                    let tr = Rect::from_min_max(r.min, pos2(pick.min.x - 8.0, r.max.y));
                    let pc = p.with_clip_rect(tr);
                    pc.text(
                        pos2(tr.min.x, r.min.y + 8.0),
                        Align2::LEFT_TOP,
                        row.label,
                        crate::tokens::font(13.0),
                        lk.text,
                    );
                    pc.text(
                        pos2(tr.min.x, r.min.y + 27.0),
                        Align2::LEFT_TOP,
                        row.detail,
                        crate::tokens::font(11.0),
                        lk.text_faint,
                    );
                    let resp = ui.interact(tr, Id::unique(("eve-ai-perm-row", row.key)), Sense::hover());
                    resp.on_hover_text(row.detail);
                    if let Some(n) = policy_pick(ui, lk, pick, row.policy, row.sensitive, row.key) {
                        let policy = ["allow", "ask", "block"][n as usize].to_string();
                        out.push(Action::Command(Command::AiSetPerm { act: row.key.to_string(), policy }));
                    }
                }

                // AI를 쓰지 않을 사이트
                ui.add_space(14.0);
                ui.label(egui::RichText::new("AI를 쓰지 않을 사이트").size(13.0).color(lk.text));
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("이 사이트는 AI가 읽지도, 이동하지도, 누르지도 않습니다 (은행·병원 등)")
                            .size(11.0)
                            .color(lk.text_faint),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                for h in v.blocked_sites {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
                    let p = ui.painter().clone();
                    p.text(
                        pos2(r.min.x + 4.0, r.center().y),
                        Align2::LEFT_CENTER,
                        h,
                        crate::tokens::font(12.5),
                        lk.text,
                    );
                    let del = Rect::from_min_size(pos2(r.max.x - 28.0, r.min.y + 2.0), vec2(26.0, 26.0));
                    if icon_btn(ui, lk, del, Icon::Close, "목록에서 빼기", &format!("unblock-{h}")) {
                        out.push(Action::Command(Command::AiUnblockSite(h.clone())));
                    }
                }
                let host = v.host.trim_start_matches("www.");
                if !host.is_empty() && !v.blocked_sites.iter().any(|b| b == host) {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
                    let (add, _) = text_btn(
                        ui,
                        lk,
                        pos2(r.max.x, r.min.y + 3.0),
                        &format!("{host} 추가"),
                        false,
                        true,
                        "block-here",
                    );
                    if add {
                        out.push(Action::Command(Command::AiBlockSite(host.to_string())));
                    }
                } else if v.blocked_sites.is_empty() {
                    ui.label(egui::RichText::new("없음").size(12.0).color(lk.text_faint));
                }

                // 가리기
                ui.add_space(12.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
                let p = ui.painter().clone();
                p.text(
                    r.min + vec2(0.0, 4.0),
                    Align2::LEFT_TOP,
                    "카드 번호·주민번호 가리기",
                    crate::tokens::font(13.0),
                    lk.text,
                );
                p.text(
                    r.min + vec2(0.0, 23.0),
                    Align2::LEFT_TOP,
                    "페이지를 AI에게 보내기 전에 가립니다",
                    crate::tokens::font(11.0),
                    lk.text_faint,
                );
                let sw = Rect::from_min_size(pos2(r.max.x - 40.0, r.min.y + 8.0), vec2(36.0, 20.0));
                if crate::site::switch(ui, lk, sw, v.mask, Id::unique("eve-ai-mask")) {
                    out.push(Action::Command(Command::AiToggleMask));
                }
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "비밀번호 보관함의 비밀번호와 민감한 칸에 적힌 값은 AI에게 보내지 않습니다.",
                        )
                        .size(11.0)
                        .color(lk.text_faint),
                    )
                    .wrap(),
                );
                ui.add_space(10.0);
            });
        });
    });
}

fn ext_view(ui: &mut Ui, lk: &Look, st: &mut AiUi, v: &AiView, body: Rect, out: &mut Vec<Action>) {
    let pad = 14.0;
    if let Some(d) = v.draft {
        draft_view(ui, lk, st, d, body, out);
        return;
    }
    let p = ui.painter().clone();
    let x0 = body.min.x + pad;
    let w = body.width() - 2.0 * pad;
    let mut y = body.min.y + 6.0;
    p.text(pos2(x0, y), Align2::LEFT_TOP, "어떤 기능이 필요하세요?", crate::tokens::font(13.5), lk.text);
    y += 24.0;
    let box_r = Rect::from_min_size(pos2(x0, y), vec2(w, 84.0));
    p.rect_filled(box_r, CornerRadius::same(12), lk.hover);
    p.rect_stroke(box_r, CornerRadius::same(12), Stroke::new(1.0_f32, lk.edge), StrokeKind::Inside);
    let inner = box_r.shrink2(vec2(12.0, 10.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    let resp = child.add_sized(
        inner.size(),
        egui::TextEdit::multiline(&mut st.ext_input)
            .id(Id::unique("eve-ai-ext-input"))
            .frame(egui::Frame::NONE)
            .font(crate::tokens::font(13.0))
            .text_color(lk.text)
            .hint_text("예: 유튜브에서 쇼츠 숨기기\n예: 모든 사이트에서 글자를 조금 크게"),
    );
    if st.focus_input {
        resp.request_focus();
        st.focus_input = false;
    }
    y = box_r.max.y + 10.0;
    let can = !v.making && !st.ext_input.trim().is_empty();
    let (make, r) =
        text_btn(ui, lk, pos2(box_r.max.x, y), if v.making { "만드는 중…" } else { "만들기" }, true, can, "make");
    if v.making {
        egui::Spinner::new()
            .size(14.0)
            .color(lk.text_faint)
            .paint_at(ui, Rect::from_center_size(pos2(r.min.x - 16.0, r.center().y), vec2(14.0, 14.0)));
    }
    if make {
        out.push(Action::Command(Command::AiMakeExtension(st.ext_input.trim().to_string())));
    }
    p.text(
        pos2(x0, r.center().y),
        Align2::LEFT_CENTER,
        "설치 전에 코드와 권한을 보여 드려요",
        crate::tokens::font(11.0),
        lk.text_faint,
    );
    y = r.max.y + 12.0;
    if let Some(e) = v.ext_error {
        let g = p.layout(e.to_string(), crate::tokens::font(12.0), danger(lk), w);
        let h = g.size().y;
        p.galley(pos2(x0, y), g, danger(lk));
        y += h + 10.0;
    }

    // 설치된 확장
    p.line_segment([pos2(body.min.x + 1.0, y), pos2(body.max.x - 1.0, y)], Stroke::new(1.0_f32, lk.edge));
    y += 12.0;
    p.text(
        pos2(x0, y),
        Align2::LEFT_TOP,
        format!("설치된 확장 {}", v.extensions.len()),
        crate::tokens::font(12.0),
        lk.text_dim,
    );
    y += 24.0;
    if v.extensions.is_empty() {
        p.text(pos2(x0, y), Align2::LEFT_TOP, "아직 없습니다", crate::tokens::font(12.0), lk.text_faint);
        return;
    }
    let list = Rect::from_min_max(pos2(body.min.x + 4.0, y), pos2(body.max.x - 4.0, body.max.y - 8.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt("eve-ai-exts").auto_shrink([false, false]).show(&mut child, |ui| {
        for (i, e) in v.extensions.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
            let row = r.shrink2(vec2(10.0, 2.0));
            let pp = ui.painter().clone();
            let tr = Rect::from_min_max(row.min, pos2(row.max.x - 84.0, row.max.y));
            let pc = pp.with_clip_rect(tr);
            pc.text(
                pos2(tr.min.x, tr.min.y + 8.0),
                Align2::LEFT_TOP,
                &e.name,
                crate::tokens::font(13.0),
                if e.enabled { lk.text } else { lk.text_faint },
            );
            let detail =
                if e.description.is_empty() { e.sites.clone() } else { format!("{} · {}", e.sites, e.description) };
            pc.text(
                pos2(tr.min.x, tr.min.y + 28.0),
                Align2::LEFT_TOP,
                detail,
                crate::tokens::font(11.0),
                lk.text_faint,
            );
            let sw = Rect::from_min_size(pos2(row.max.x - 76.0, row.center().y - 10.0), vec2(36.0, 20.0));
            if crate::site::switch(ui, lk, sw, e.enabled, Id::unique(("eve-ext-sw", i))) {
                out.push(Action::Command(Command::ExtToggle(i)));
            }
            let del = Rect::from_min_size(pos2(row.max.x - 30.0, row.center().y - 14.0), vec2(28.0, 28.0));
            if icon_btn(ui, lk, del, Icon::Trash, "삭제", &format!("del{i}")) {
                out.push(Action::Command(Command::ExtDelete(i)));
            }
        }
    });
}

fn draft_view(ui: &mut Ui, lk: &Look, st: &mut AiUi, d: &ExtDraft, body: Rect, out: &mut Vec<Action>) {
    let pad = 14.0;
    if st.code.as_ref().is_none_or(|c| c.0 != d.rev) {
        st.code = Some((d.rev, d.js.clone(), d.css.clone(), d.background.clone()));
        st.code_open = false;
    }
    // 아래 버튼
    let by = body.max.y - pad - 30.0;
    let has_danger = d.perms.iter().any(|(l, _)| *l == PermLevel::Danger);
    let (install, r) = text_btn(ui, lk, pos2(body.max.x - pad, by), "설치", true, true, "install");
    let (retry, r2) = text_btn(ui, lk, pos2(r.min.x - 8.0, by), "다시 만들기", false, true, "retry");
    let (discard, _) = text_btn(ui, lk, pos2(r2.min.x - 8.0, by), "버리기", false, true, "discard");
    if install && let Some((_, js, css, background)) = &st.code {
        out.push(Action::Command(Command::ExtInstall {
            js: js.clone(),
            css: css.clone(),
            background: background.clone(),
        }));
        st.code = None;
        st.ext_input.clear();
    }
    if retry {
        out.push(Action::Command(Command::ExtRetry));
    }
    if discard {
        out.push(Action::Command(Command::ExtDiscard));
        st.code = None;
    }

    let area = Rect::from_min_max(pos2(body.min.x + 4.0, body.min.y), pos2(body.max.x - 4.0, by - 10.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt("eve-ai-draft").auto_shrink([false, false]).show(&mut child, |ui| {
        let w = ui.available_width() - 20.0;
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Puzzle, lk.accent);
                    ui.label(egui::RichText::new(&d.name).size(15.0).color(lk.text));
                });
                if !d.description.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(&d.description).size(12.5).color(lk.text_dim)).wrap());
                }
                ui.add_space(10.0);
                ui.label(egui::RichText::new("이 확장이 하는 일").size(12.0).color(lk.text_faint));
                ui.add_space(2.0);
                for (level, text) in &d.perms {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
                        let c = match level {
                            PermLevel::Danger => danger(lk),
                            PermLevel::Caution => caution(lk),
                            PermLevel::Info => lk.text_faint,
                        };
                        ui.painter().circle_filled(r.center(), 3.5, c);
                        let color = if *level == PermLevel::Info { lk.text_dim } else { c };
                        ui.add(egui::Label::new(egui::RichText::new(text).size(12.5).color(color)).wrap());
                    });
                }
                if has_danger {
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "개인 정보가 밖으로 나갈 수 있는 기능이 있습니다. 코드를 확인한 뒤 설치하세요.",
                            )
                            .size(12.0)
                            .color(danger(lk)),
                        )
                        .wrap(),
                    );
                }
                ui.add_space(10.0);
                let label = if st.code_open { "코드 숨기기" } else { "코드 보기 · 고치기" };
                let resp = ui.add(
                    egui::Label::new(egui::RichText::new(label).size(12.5).color(lk.accent)).sense(Sense::click()),
                );
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    st.code_open = !st.code_open;
                }
                if st.code_open
                    && let Some((_, js, css, background)) = st.code.as_mut()
                {
                    let has_bg = !background.trim().is_empty();
                    if !js.trim().is_empty() || !has_bg {
                        ui.add_space(6.0);
                        if has_bg {
                            ui.label(egui::RichText::new("페이지 코드").size(11.5).color(lk.text_faint));
                        }
                        code_box(ui, lk, js, "js", w, 240.0);
                    }
                    if has_bg {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("브라우저 코드").size(11.5).color(lk.text_faint));
                        code_box(ui, lk, background, "bg", w, 240.0);
                    }
                    if !css.trim().is_empty() {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("CSS").size(11.5).color(lk.text_faint));
                        code_box(ui, lk, css, "css", w, 90.0);
                    }
                }
            });
        });
    });
}

fn code_box(ui: &mut Ui, lk: &Look, text: &mut String, key: &str, w: f32, h: f32) {
    egui::Frame::NONE
        .fill(lk.hover)
        .stroke(Stroke::new(1.0_f32, lk.edge))
        .corner_radius(CornerRadius::same(radius::control()))
        .inner_margin(8.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(("eve-ai-code", key)).max_height(h).show(ui, |ui| {
                ui.add_sized(
                    vec2(w - 18.0, h),
                    egui::TextEdit::multiline(text)
                        .id(Id::unique(("eve-ai-code-edit", key)))
                        .frame(egui::Frame::NONE)
                        .code_editor()
                        .font(crate::tokens::mono(11.5))
                        .text_color(lk.text),
                );
            });
        });
}

#[cfg(test)]
mod tests {

    #[test]
    fn ask_about_fills_input_without_sending() {
        let mut a = AiUi::default();
        a.ask_about("  고른 글 ");
        assert!(a.open && a.tab == AiTab::Chat && a.focus_input);
        assert_eq!(a.input, "이 글에 대해: «고른 글»\n");
    }
    use super::*;

    #[test]
    fn markdown_lite_keeps_text() {
        let pal = crate::tokens::Palette::default_dark();
        let lk = Look {
            pal: &pal,
            backdrop: None,
            glass: false,
            screen: Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0)),
            see_through: false,
            desk: None,
        };
        let job = md_job("# 제목\n- **굵게** 와 `코드`\n```\nlet x = 1;\n```\n끝", &lk, 300.0);
        assert_eq!(job.text, "제목\n• 굵게 와 코드\n\nlet x = 1;\n\n끝");
    }
}
