//! 브라우저 크롬: 창 버튼, 탭, 주소 입력. (`docs/design.md` 4·9·13장)
//!
//! ```text
//! 세로 탭 (레일)            세로 탭 (펼침)                 상단 탭
//! ┌──┬──────────┐        ┌────────┬──────────┐        ┌───────────────────┐
//! │●●│          │        │●●  ← → │          │        │●● 탭 탭 탭  +  ⌕ │
//! │S │  웹 페이지 │        │⌕ 주소   │  웹 페이지 │        ├───────────────────┤
//! │G │          │        │● 탭     │          │        │      웹 페이지       │
//! │+ │          │        │○ 탭     │          │        │                   │
//! └──┴──────────┘        └────────┴──────────┘        └───────────────────┘
//! ```

use egui::{Align2, Color32, CornerRadius, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::icons::{self, Icon};
use crate::tokens::{Palette, layout, lerp, motion, radius, space};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TabLayout {
    #[default]
    Vertical,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlsSide {
    Left,
    Right,
}

impl ControlsSide {
    /// macOS는 왼쪽, 그 밖은 오른쪽 (`docs/design.md` 13.3)
    pub fn for_this_os() -> Self {
        if cfg!(target_os = "macos") { ControlsSide::Left } else { ControlsSide::Right }
    }
}

/// 탭의 메모리 상태를 보여주는 등불 점
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lamp {
    Active,
    Background,
    Frozen,
    Asleep,
}

#[derive(Clone, Debug)]
pub struct TabView {
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub lamp: Lamp,
}

impl TabView {
    pub fn label(&self) -> &str {
        if !self.title.trim().is_empty() {
            &self.title
        } else if !self.url.is_empty() && self.url != "about:blank" {
            &self.url
        } else {
            "새 탭"
        }
    }

    /// 레일에 보일 글자 하나
    pub fn initial(&self) -> String {
        let host = self.url.split("://").nth(1).unwrap_or("").trim_start_matches("www.");
        let src = if !host.is_empty() { host } else { self.label() };
        src.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "·".into())
    }
}

/// 화면에 그릴 정보 (매 프레임 앱이 만든다)
pub struct Frame<'a> {
    pub tabs: &'a [TabView],
    pub active: usize,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub loading: bool,
    pub url: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAction {
    Close,
    Minimize,
    ToggleMaximize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Activate(usize),
    Close(usize),
    NewTab,
    Back,
    Forward,
    Reload,
    /// 주소창에 입력한 그대로 (주소로 바꾸는 일은 앱이 한다)
    Navigate(String),
    Window(WindowAction),
    /// 빈 곳을 끌어 창 옮기기 시작
    DragWindow,
    /// 주소 입력을 닫았다 (키보드를 웹 페이지로 돌려준다)
    AddressClosed,
}

/// UI가 프레임 사이에 기억하는 것
pub struct ChromeState {
    pub layout: TabLayout,
    pub sidebar_expanded: bool,
    pub controls: ControlsSide,
    pub maximized: bool,
    address_open: bool,
    address_text: String,
    address_focus_pending: bool,
}

impl Default for ChromeState {
    fn default() -> Self {
        ChromeState {
            layout: TabLayout::Vertical,
            sidebar_expanded: false,
            controls: ControlsSide::for_this_os(),
            maximized: false,
            address_open: false,
            address_text: String::new(),
            address_focus_pending: false,
        }
    }
}

impl ChromeState {
    /// 주소 입력을 연다. 지금 주소를 미리 채워 두고 전체 선택한다.
    pub fn open_address(&mut self, current_url: &str) {
        self.address_open = true;
        self.address_text = if current_url == "about:blank" { String::new() } else { current_url.to_string() };
        self.address_focus_pending = true;
    }

    pub fn close_address(&mut self) {
        self.address_open = false;
    }

    pub fn address_open(&self) -> bool {
        self.address_open
    }
}

/// 크롬을 그리고, 사용자가 한 일과 웹 페이지 영역을 돌려준다.
pub fn draw(
    ui: &mut Ui,
    pal: &Palette,
    st: &mut ChromeState,
    f: &Frame,
    paint_content: &mut dyn FnMut(&mut Ui, Rect),
) -> (Vec<Action>, Rect) {
    let mut out = Vec::new();
    let screen = ui.max_rect();
    let g = if st.maximized { 0.0 } else { layout::GAP };
    ui.painter().rect_filled(screen, 0.0_f32, pal.bg);

    // 창 둘레 여백은 창을 끄는 손잡이
    drag_margins(ui, screen, g.max(4.0), &mut out);

    let content = match st.layout {
        TabLayout::Vertical => {
            let w = ui.ctx().animate_value_with_time(
                Id::new("eve-side-width"),
                if st.sidebar_expanded { layout::SIDEBAR } else { layout::RAIL },
                motion::MEDIUM,
            );
            let side = Rect::from_min_size(screen.min + vec2(g, g), vec2(w, screen.height() - 2.0 * g));
            if st.sidebar_expanded || w > layout::RAIL + 40.0 {
                sidebar(ui, pal, st, f, side, &mut out);
            } else {
                rail(ui, pal, st, f, side, &mut out);
            }
            let top = if st.controls == ControlsSide::Right {
                // 세로 탭 + 오른쪽 버튼: 오른쪽 위에 버튼만 띄우고 콘텐츠를 내린다
                let bar =
                    Rect::from_min_max(pos2(side.max.x + g, screen.min.y), pos2(screen.max.x, screen.min.y + 40.0));
                drag_area(ui, bar, "corner-drag", &mut out);
                let caps = Rect::from_min_size(pos2(screen.max.x - g - 104.0, screen.min.y + 6.0), vec2(104.0, 28.0));
                window_controls(ui, pal, caps, st, &mut out);
                40.0
            } else {
                g
            };
            Rect::from_min_max(pos2(side.max.x + g, screen.min.y + top), screen.max - vec2(g, g))
        }
        TabLayout::Top => {
            let strip = Rect::from_min_size(screen.min + vec2(g, g), vec2(screen.width() - 2.0 * g, layout::STRIP));
            top_strip(ui, pal, st, f, strip, &mut out);
            Rect::from_min_max(pos2(screen.min.x + g, strip.max.y + g), screen.max - vec2(g, g))
        }
    };

    // 웹 페이지 자리: 앱이 Servo 화면을 여기에 복사해 넣는다 (주소 입력보다 먼저 그려야 그 아래에 깔린다)
    ui.painter().rect_filled(content, 0.0_f32, Color32::WHITE);
    paint_content(ui, content);

    if st.address_open {
        address_overlay(ui, pal, st, screen, &mut out);
    }
    (out, content)
}

fn drag_margins(ui: &mut Ui, screen: Rect, g: f32, out: &mut Vec<Action>) {
    let bands = [
        Rect::from_min_max(screen.min, pos2(screen.max.x, screen.min.y + g)),
        Rect::from_min_max(pos2(screen.min.x, screen.max.y - g), screen.max),
        Rect::from_min_max(screen.min, pos2(screen.min.x + g, screen.max.y)),
        Rect::from_min_max(pos2(screen.max.x - g, screen.min.y), screen.max),
    ];
    for (i, r) in bands.into_iter().enumerate() {
        drag_area(ui, r, ("margin", i), out);
    }
}

fn drag_area(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash, out: &mut Vec<Action>) {
    let r = ui.interact(rect, Id::new(("eve-drag", id)), Sense::click_and_drag());
    if r.double_clicked() {
        out.push(Action::Window(WindowAction::ToggleMaximize));
    } else if r.drag_started() {
        out.push(Action::DragWindow);
    }
}

fn panel(ui: &Ui, pal: &Palette, rect: Rect) {
    let p = ui.painter();
    p.rect_filled(rect, radius::PANEL, pal.surface);
    p.rect_stroke(rect, radius::PANEL, Stroke::new(1.0_f32, pal.edge), StrokeKind::Inside);
}

/// 아이콘 버튼 (32×32, 마우스를 올리면 옅은 면, 누르면 살짝 작아짐)
fn icon_button(ui: &mut Ui, pal: &Palette, rect: Rect, icon: Icon, enabled: bool, label: &str) -> bool {
    let id = Id::new(("eve-ib", label, rect.min.x as i32, rect.min.y as i32));
    let r = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let t = ui.ctx().animate_bool_with_time(id.with("h"), enabled && r.hovered(), motion::COLOR);
    let press = if r.is_pointer_button_down_on() { 0.94 } else { 1.0 };
    let p = ui.painter();
    p.rect_filled(rect.shrink(1.0), radius::CONTROL, lerp(Color32::TRANSPARENT, pal.hover, t));
    let color = if !enabled { pal.text_faint.gamma_multiply(0.5) } else { lerp(pal.text_dim, pal.text, t) };
    let ir = Rect::from_center_size(rect.center(), vec2(16.0, 16.0) * press);
    icons::paint(p, ir, icon, color);
    r.on_hover_text(label).clicked() && enabled
}

/// 창 버튼 — 캡슐: 평소엔 회색 점, 마우스를 올리면 색이 피어난다 (`docs/design.md` 13.2)
fn window_controls(ui: &mut Ui, pal: &Palette, rect: Rect, st: &ChromeState, out: &mut Vec<Action>) {
    let order: [(WindowAction, Color32, &str); 3] = match st.controls {
        ControlsSide::Left => [
            (WindowAction::Close, Color32::from_rgb(0xFF, 0x5F, 0x57), "닫기"),
            (WindowAction::Minimize, Color32::from_rgb(0xFE, 0xBC, 0x2E), "최소화"),
            (WindowAction::ToggleMaximize, Color32::from_rgb(0x28, 0xC8, 0x40), "최대화"),
        ],
        ControlsSide::Right => [
            (WindowAction::Minimize, Color32::from_rgb(0xFE, 0xBC, 0x2E), "최소화"),
            (WindowAction::ToggleMaximize, Color32::from_rgb(0x28, 0xC8, 0x40), "최대화"),
            (WindowAction::Close, Color32::from_rgb(0xFF, 0x5F, 0x57), "닫기"),
        ],
    };
    let w: f32 = 18.0 * 3.0 + 4.0 * 2.0 + 12.0;
    let caps = Rect::from_center_size(rect.center(), vec2(w.min(rect.width()), 24.0));
    let id = Id::new("eve-wc");
    let hover_any = ui.rect_contains_pointer(caps);
    let t = ui.ctx().animate_bool_with_time(id, hover_any, motion::SHORT);
    let p = ui.painter();
    p.rect_filled(caps, 12.0_f32, pal.hover);
    p.rect_stroke(caps, 12.0_f32, Stroke::new(1.0_f32, pal.edge), StrokeKind::Inside);
    for (i, (action, color, label)) in order.into_iter().enumerate() {
        let c = pos2(caps.min.x + 6.0 + 9.0 + i as f32 * 22.0, caps.center().y);
        let hit = Rect::from_center_size(c, vec2(20.0, 20.0));
        let r = ui.interact(hit, id.with(i), Sense::click());
        // 30ms씩 늦게 피어난다
        let ti = ((t * motion::SHORT - i as f32 * 0.03) / (motion::SHORT - 0.06)).clamp(0.0, 1.0);
        let radius = 4.0 + 2.0 * ti;
        let fill = lerp(pal.text_faint.gamma_multiply(0.8), color, ti);
        let p = ui.painter();
        p.circle_filled(c, if r.is_pointer_button_down_on() { radius * 0.85 } else { radius }, fill);
        if ti > 0.6 {
            let glyph = Color32::from_black_alpha((160.0 * ti) as u8);
            let s = 3.0;
            match action {
                WindowAction::Close => {
                    p.line_segment([c + vec2(-s, -s), c + vec2(s, s)], Stroke::new(1.4_f32, glyph));
                    p.line_segment([c + vec2(s, -s), c + vec2(-s, s)], Stroke::new(1.4_f32, glyph));
                }
                WindowAction::Minimize => {
                    p.line_segment([c + vec2(-s, 0.0), c + vec2(s, 0.0)], Stroke::new(1.4_f32, glyph));
                }
                WindowAction::ToggleMaximize => {
                    p.line_segment([c + vec2(-s, s), c + vec2(s, -s)], Stroke::new(1.4_f32, glyph));
                    p.line_segment([c + vec2(0.5, -s), c + vec2(s, -s)], Stroke::new(1.4_f32, glyph));
                    p.line_segment([c + vec2(s, -s), c + vec2(s, -0.5)], Stroke::new(1.4_f32, glyph));
                }
            }
        }
        let label = if action == WindowAction::ToggleMaximize && st.maximized { "원래 크기로" } else { label };
        if r.on_hover_text(label).clicked() {
            out.push(Action::Window(action));
        }
    }
}

fn lamp(ui: &Ui, pal: &Palette, center: egui::Pos2, l: Lamp, loading: bool, r: f32) {
    let p = ui.painter();
    match l {
        Lamp::Asleep => {
            p.circle_stroke(center, r - 0.75, Stroke::new(1.5_f32, pal.text_faint));
        }
        _ => {
            let a = match l {
                Lamp::Active => 1.0,
                Lamp::Background => 0.6,
                _ => 0.3,
            };
            // 불러오는 중이면 등불이 천천히 숨 쉰다
            let pulse = if loading {
                ui.ctx().request_repaint();
                let t = ui.input(|i| i.time) as f32;
                0.55 + 0.45 * (t * 4.0).sin().abs()
            } else {
                1.0
            };
            p.circle_filled(center, r, pal.accent.gamma_multiply(a * pulse));
        }
    }
}

/// 접힌 세로 레일 (64px)
fn rail(ui: &mut Ui, pal: &Palette, st: &mut ChromeState, f: &Frame, rect: Rect, out: &mut Vec<Action>) {
    panel(ui, pal, rect);
    drag_area(ui, rect, "rail", out);
    let mut y = rect.min.y + space::M;
    if st.controls == ControlsSide::Left {
        window_controls(ui, pal, Rect::from_min_size(pos2(rect.min.x, y), vec2(rect.width(), 24.0)), st, out);
        y += 24.0 + space::L;
    }
    let x = rect.center().x;
    let row = |y: f32| Rect::from_center_size(pos2(x, y + 16.0), vec2(32.0, 32.0));
    if icon_button(ui, pal, row(y), Icon::Search, true, "주소 입력 (Ctrl+L)") {
        st.open_address(f.url);
    }
    y += 32.0 + space::S;
    if icon_button(ui, pal, row(y), Icon::Back, f.can_go_back, "뒤로") {
        out.push(Action::Back);
    }
    y += 32.0 + space::L;

    // 탭 타일 (40×40). 선택 강조는 이전 탭에서 미끄러져 온다
    let tile = 40.0;
    let hl_y = ui.ctx().animate_value_with_time(
        Id::new("eve-rail-hl"),
        y + f.active as f32 * (tile + space::S),
        motion::MEDIUM,
    );
    if !f.tabs.is_empty() {
        let hl = Rect::from_min_size(pos2(x - tile / 2.0, hl_y), vec2(tile, tile));
        ui.painter().rect_filled(hl, 10.0_f32, pal.selected);
        ui.painter().rect_stroke(hl, 10.0_f32, Stroke::new(1.0_f32, pal.edge_strong), StrokeKind::Inside);
    }
    let bottom_reserved = rect.max.y - space::M - 3.0 * 32.0 - 2.0 * space::XS;
    for (i, t) in f.tabs.iter().enumerate() {
        let r = Rect::from_min_size(pos2(x - tile / 2.0, y), vec2(tile, tile));
        if r.max.y > bottom_reserved - tile {
            break;
        }
        let id = Id::new(("eve-rail-tab", i));
        let resp = ui.interact(r, id, Sense::click());
        let h = ui.ctx().animate_bool_with_time(id, resp.hovered() && i != f.active, motion::COLOR);
        let p = ui.painter();
        if i != f.active {
            p.rect_filled(r, 10.0_f32, lerp(pal.hover.gamma_multiply(0.5), pal.hover, h));
            p.rect_stroke(r, 10.0_f32, Stroke::new(1.0_f32, pal.edge), StrokeKind::Inside);
        }
        let color = if i == f.active { pal.text } else { lerp(pal.text_dim, pal.text, h) };
        p.text(r.center(), Align2::CENTER_CENTER, t.initial(), FontId::proportional(13.0), color);
        lamp(ui, pal, pos2(r.min.x - 7.0, r.center().y), t.lamp, t.loading && i == f.active, 3.0);
        let resp = resp.on_hover_text(t.label());
        if resp.clicked() {
            out.push(Action::Activate(i));
        }
        if resp.middle_clicked() {
            out.push(Action::Close(i));
        }
        y += tile + space::S;
    }
    let add = Rect::from_min_size(pos2(x - tile / 2.0, y), vec2(tile, tile));
    if add.max.y <= bottom_reserved {
        let resp = ui.interact(add, Id::new("eve-rail-add"), Sense::click());
        let h = ui.ctx().animate_bool_with_time(Id::new("eve-rail-add-h"), resp.hovered(), motion::COLOR);
        ui.painter().rect_stroke(
            add,
            10.0_f32,
            Stroke::new(1.0_f32, lerp(pal.edge_strong, pal.accent, h * 0.6)),
            StrokeKind::Inside,
        );
        icons::paint(ui.painter(), Rect::from_center_size(add.center(), vec2(16.0, 16.0)), Icon::Plus, pal.text_faint);
        if resp.on_hover_text("새 탭 (Ctrl+T)").clicked() {
            out.push(Action::NewTab);
        }
    }

    // 아래: 탭 위치 바꾸기, 펼치기
    let mut by = rect.max.y - space::M - 32.0;
    if icon_button(ui, pal, row(by - 16.0), Icon::Expand, true, "사이드바 펼치기") {
        st.sidebar_expanded = true;
    }
    by -= 32.0 + space::XS;
    if icon_button(ui, pal, row(by - 16.0), Icon::LayoutTop, true, "상단 탭으로 바꾸기") {
        st.layout = TabLayout::Top;
    }
}

/// 펼친 사이드바 (248px)
fn sidebar(ui: &mut Ui, pal: &Palette, st: &mut ChromeState, f: &Frame, rect: Rect, out: &mut Vec<Action>) {
    panel(ui, pal, rect);
    drag_area(ui, rect, "sidebar", out);
    let inner = rect.shrink(space::M);
    let mut y = inner.min.y;

    // 맨 위 줄: 창 버튼(왼쪽일 때) + 뒤로·앞으로·새로고침
    let top_row = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), 28.0));
    if st.controls == ControlsSide::Left {
        window_controls(ui, pal, Rect::from_min_size(top_row.min, vec2(76.0, 28.0)), st, out);
    }
    let nav = |i: f32| Rect::from_min_size(pos2(top_row.max.x - (3.0 - i) * 28.0, y), vec2(28.0, 28.0));
    if icon_button(ui, pal, nav(0.0), Icon::Back, f.can_go_back, "뒤로") {
        out.push(Action::Back);
    }
    if icon_button(ui, pal, nav(1.0), Icon::Forward, f.can_go_forward, "앞으로") {
        out.push(Action::Forward);
    }
    if icon_button(ui, pal, nav(2.0), Icon::Reload, true, "새로고침 (Ctrl+R)") {
        out.push(Action::Reload);
    }
    y += 28.0 + space::L;

    // 주소 (누르면 주소 입력이 열린다)
    let addr = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), 32.0));
    let resp = ui.interact(addr, Id::new("eve-side-addr"), Sense::click());
    let h = ui.ctx().animate_bool_with_time(Id::new("eve-side-addr-h"), resp.hovered(), motion::COLOR);
    let p = ui.painter();
    p.rect_filled(addr, radius::CONTROL, lerp(pal.hover, pal.selected, h));
    p.rect_stroke(addr, radius::CONTROL, Stroke::new(1.0_f32, pal.edge_strong), StrokeKind::Inside);
    icons::paint(p, Rect::from_min_size(addr.min + vec2(8.0, 8.0), vec2(16.0, 16.0)), Icon::Search, pal.text_faint);
    let shown = if f.url.is_empty() || f.url == "about:blank" {
        "검색 또는 주소 입력".to_string()
    } else {
        short_url(f.url)
    };
    let text_rect = Rect::from_min_max(addr.min + vec2(32.0, 0.0), addr.max - vec2(8.0, 0.0));
    p.with_clip_rect(text_rect).text(
        pos2(text_rect.min.x, addr.center().y),
        Align2::LEFT_CENTER,
        shown,
        FontId::proportional(13.0),
        pal.text_faint,
    );
    if resp.on_hover_text("주소 입력 (Ctrl+L)").clicked() {
        st.open_address(f.url);
    }
    y += 32.0 + space::L;

    // 탭 목록 (행 32px). 선택 강조가 미끄러진다
    let row_h = layout::TAB_ROW;
    let hl_y =
        ui.ctx().animate_value_with_time(Id::new("eve-side-hl"), y + f.active as f32 * (row_h + 2.0), motion::MEDIUM);
    if !f.tabs.is_empty() {
        let hl = Rect::from_min_size(pos2(inner.min.x, hl_y), vec2(inner.width(), row_h));
        ui.painter().rect_filled(hl, radius::CONTROL, pal.selected);
        ui.painter().rect_stroke(hl, radius::CONTROL, Stroke::new(1.0_f32, pal.edge), StrokeKind::Inside);
    }
    let list_bottom = inner.max.y - 32.0 - space::S;
    for (i, t) in f.tabs.iter().enumerate() {
        let r = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), row_h));
        if r.max.y > list_bottom - row_h {
            break;
        }
        if tab_row(ui, pal, r, i, t, i == f.active, out) {
            out.push(Action::Activate(i));
        }
        y += row_h + 2.0;
    }
    let add = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), row_h));
    if add.max.y <= list_bottom {
        let resp = ui.interact(add, Id::new("eve-side-add"), Sense::click());
        let h = ui.ctx().animate_bool_with_time(Id::new("eve-side-add-h"), resp.hovered(), motion::COLOR);
        let p = ui.painter();
        p.rect_filled(add, radius::CONTROL, lerp(Color32::TRANSPARENT, pal.hover, h));
        icons::paint(p, Rect::from_min_size(add.min + vec2(8.0, 8.0), vec2(16.0, 16.0)), Icon::Plus, pal.text_faint);
        p.text(
            add.min + vec2(32.0, row_h / 2.0),
            Align2::LEFT_CENTER,
            "새 탭",
            FontId::proportional(13.0),
            pal.text_faint,
        );
        if resp.clicked() {
            out.push(Action::NewTab);
        }
    }

    // 아래 줄: 탭 위치 바꾸기, 접기
    let b = inner.max.y - 32.0;
    if icon_button(
        ui,
        pal,
        Rect::from_min_size(pos2(inner.max.x - 64.0 - space::XS, b), vec2(32.0, 32.0)),
        Icon::LayoutTop,
        true,
        "상단 탭으로 바꾸기",
    ) {
        st.layout = TabLayout::Top;
    }
    if icon_button(
        ui,
        pal,
        Rect::from_min_size(pos2(inner.max.x - 32.0, b), vec2(32.0, 32.0)),
        Icon::Collapse,
        true,
        "사이드바 접기",
    ) {
        st.sidebar_expanded = false;
    }
}

/// 탭 한 줄. 눌렸으면 true. 닫기 버튼은 마우스를 올렸을 때만 보인다.
fn tab_row(ui: &mut Ui, pal: &Palette, r: Rect, i: usize, t: &TabView, active: bool, out: &mut Vec<Action>) -> bool {
    let id = Id::new(("eve-tab", i));
    let resp = ui.interact(r, id, Sense::click());
    let hovered = ui.rect_contains_pointer(r);
    let h = ui.ctx().animate_bool_with_time(id.with("h"), hovered && !active, motion::COLOR);
    let p = ui.painter();
    p.rect_filled(r, radius::CONTROL, lerp(Color32::TRANSPARENT, pal.hover, h));
    lamp(ui, pal, pos2(r.min.x + 12.0, r.center().y), t.lamp, t.loading, 4.0);
    let close = Rect::from_center_size(pos2(r.max.x - 14.0, r.center().y), vec2(22.0, 22.0));
    let text_max = if hovered { close.min.x - 4.0 } else { r.max.x - 8.0 };
    let color = if active {
        pal.text
    } else if t.lamp == Lamp::Asleep {
        pal.text_faint
    } else {
        lerp(pal.text_dim, pal.text, h)
    };
    let font = FontId::proportional(13.0);
    let tr = Rect::from_min_max(pos2(r.min.x + 24.0, r.min.y), pos2(text_max, r.max.y));
    p.with_clip_rect(tr).text(pos2(tr.min.x, r.center().y), Align2::LEFT_CENTER, t.label(), font, color);
    if hovered {
        let cr = ui.interact(close, id.with("x"), Sense::click());
        let ch = cr.hovered();
        if ch {
            ui.painter().rect_filled(close, 6.0_f32, pal.hover);
        }
        icons::paint(ui.painter(), close.shrink(5.0), Icon::Close, if ch { pal.text } else { pal.text_faint });
        if cr.on_hover_text("탭 닫기 (Ctrl+W)").clicked() {
            out.push(Action::Close(i));
            return false;
        }
    }
    if resp.middle_clicked() {
        out.push(Action::Close(i));
        return false;
    }
    resp.clicked()
}

/// 상단 탭 줄 (44px)
fn top_strip(ui: &mut Ui, pal: &Palette, st: &mut ChromeState, f: &Frame, rect: Rect, out: &mut Vec<Action>) {
    panel(ui, pal, rect);
    drag_area(ui, rect, "strip", out);
    let inner = rect.shrink2(vec2(space::M, 6.0));
    let mut x = inner.min.x;
    let mut right = inner.max.x;
    if st.controls == ControlsSide::Left {
        window_controls(ui, pal, Rect::from_min_size(pos2(x, inner.min.y), vec2(76.0, inner.height())), st, out);
        x += 76.0 + space::S;
    } else {
        window_controls(
            ui,
            pal,
            Rect::from_min_size(pos2(right - 76.0, inner.min.y), vec2(76.0, inner.height())),
            st,
            out,
        );
        right -= 76.0 + space::S;
    }
    let btn = |x: f32| Rect::from_min_size(pos2(x, inner.center().y - 16.0), vec2(32.0, 32.0));
    if icon_button(ui, pal, btn(x), Icon::Back, f.can_go_back, "뒤로") {
        out.push(Action::Back);
    }
    x += 32.0;
    if icon_button(ui, pal, btn(x), Icon::Forward, f.can_go_forward, "앞으로") {
        out.push(Action::Forward);
    }
    x += 32.0;
    if icon_button(ui, pal, btn(x), Icon::Reload, true, "새로고침 (Ctrl+R)") {
        out.push(Action::Reload);
    }
    x += 32.0 + space::S;

    // 오른쪽 도구: 세로 탭으로, 주소 입력
    right -= 32.0;
    if icon_button(ui, pal, btn(right), Icon::LayoutSide, true, "세로 탭으로 바꾸기") {
        st.layout = TabLayout::Vertical;
    }
    right -= 32.0;
    if icon_button(ui, pal, btn(right), Icon::Search, true, "주소 입력 (Ctrl+L)") {
        st.open_address(f.url);
    }
    right -= space::S;

    // 탭: 폭 120~200px, 남는 자리에 맞춰 줄어든다
    let n = f.tabs.len().max(1) as f32;
    let avail = (right - x - 36.0).max(60.0);
    let tw = (avail / n).clamp(120.0, 200.0).min(avail);
    let hl_x =
        ui.ctx().animate_value_with_time(Id::new("eve-top-hl"), x + f.active as f32 * (tw + 4.0), motion::MEDIUM);
    let h = 32.0;
    let ty = inner.center().y - h / 2.0;
    if !f.tabs.is_empty() {
        let hl = Rect::from_min_size(pos2(hl_x, ty), vec2(tw, h));
        ui.painter().rect_filled(hl, radius::CONTROL, pal.selected);
        ui.painter().rect_stroke(hl, radius::CONTROL, Stroke::new(1.0_f32, pal.edge), StrokeKind::Inside);
    }
    for (i, t) in f.tabs.iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, ty), vec2(tw, h));
        if r.max.x > right - 36.0 {
            break;
        }
        if tab_row(ui, pal, r, i, t, i == f.active, out) {
            out.push(Action::Activate(i));
        }
        x += tw + 4.0;
    }
    if icon_button(ui, pal, btn(x), Icon::Plus, true, "새 탭 (Ctrl+T)") {
        out.push(Action::NewTab);
    }
}

/// 주소 입력: 화면 위쪽 가운데에 뜨는 카드. Enter로 이동, Esc나 바깥 클릭으로 닫힌다.
fn address_overlay(ui: &mut Ui, pal: &Palette, st: &mut ChromeState, screen: Rect, out: &mut Vec<Action>) {
    // 뒤를 살짝 어둡게. 바깥을 누르면 닫는다
    let scrim = ui.interact(screen, Id::new("eve-addr-scrim"), Sense::click());
    ui.painter().rect_filled(screen, 0.0_f32, Color32::from_black_alpha(90));
    let w = (screen.width() - 48.0).min(640.0);
    let card =
        Rect::from_min_size(pos2(screen.center().x - w / 2.0, screen.min.y + screen.height() * 0.14), vec2(w, 56.0));
    let p = ui.painter();
    p.rect_filled(card.expand(1.0), CornerRadius::same(radius::FLOAT), pal.edge_strong);
    p.rect_filled(card, CornerRadius::same(radius::FLOAT), pal.float);
    icons::paint(p, Rect::from_min_size(card.min + vec2(18.0, 18.0), vec2(20.0, 20.0)), Icon::Search, pal.text_faint);

    let edit_rect = Rect::from_min_max(card.min + vec2(48.0, 10.0), card.max - vec2(16.0, 10.0));
    let edit_id = Id::new("eve-addr-edit");
    let mut child = ui
        .new_child(egui::UiBuilder::new().max_rect(edit_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let resp = child.add(
        egui::TextEdit::singleline(&mut st.address_text)
            .id(edit_id)
            .frame(egui::Frame::NONE)
            .font(FontId::proportional(16.0))
            .text_color(pal.text)
            .hint_text("검색어나 주소를 입력하세요")
            .desired_width(edit_rect.width()),
    );
    if st.address_focus_pending {
        resp.request_focus();
        // 전체 선택해 두어 바로 덮어쓸 수 있게
        if let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), edit_id) {
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(st.address_text.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), edit_id);
        }
        st.address_focus_pending = false;
    }
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if enter && !st.address_text.trim().is_empty() {
        out.push(Action::Navigate(st.address_text.trim().to_string()));
        st.address_open = false;
        out.push(Action::AddressClosed);
    } else if esc || (scrim.clicked() && !ui.rect_contains_pointer(card)) {
        st.address_open = false;
        out.push(Action::AddressClosed);
    }
}

/// 사이드바에 보일 짧은 주소: 스킴과 www를 떼고, `%EB%9F%AC` 같은 인코딩을 한글로 푼다
pub fn short_url(url: &str) -> String {
    let s = url.split("://").nth(1).unwrap_or(url);
    let s = s.strip_prefix("www.").unwrap_or(s);
    percent_decode(s.trim_end_matches('/'))
}

/// 퍼센트 인코딩을 UTF-8로 푼다. 잘못된 부분은 그대로 둔다.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(title: &str, url: &str) -> TabView {
        TabView { title: title.into(), url: url.into(), loading: false, lamp: Lamp::Background }
    }

    #[test]
    fn labels_fall_back_sensibly() {
        assert_eq!(tab("러스트", "https://ko.wikipedia.org").label(), "러스트");
        assert_eq!(tab("", "https://example.com/").label(), "https://example.com/");
        assert_eq!(tab(" ", "about:blank").label(), "새 탭");
    }

    #[test]
    fn initials_come_from_host() {
        assert_eq!(tab("", "https://www.github.com/x").initial(), "G");
        assert_eq!(tab("위키", "").initial(), "위");
        assert_eq!(tab("", "about:blank").initial(), "새");
    }

    #[test]
    fn short_urls() {
        assert_eq!(short_url("https://www.servo.org/"), "servo.org");
        assert_eq!(short_url("file:///tmp/a.html"), "/tmp/a.html");
        assert_eq!(
            short_url("https://ko.wikipedia.org/wiki/%EB%9F%AC%EC%8A%A4%ED%8A%B8"),
            "ko.wikipedia.org/wiki/러스트"
        );
        assert_eq!(short_url("https://a.test/100%"), "a.test/100%");
    }
}
