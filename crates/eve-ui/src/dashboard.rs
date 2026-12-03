//! 새 탭 대시보드 (`docs/design.md` 12장): 배경 위에 유리 위젯을 격자로 놓는다.
//!
//! - 격자 12열 × 8행, 칸 사이 12px. 위젯은 칸 단위 위치·크기를 갖고 서로 겹치지 않는다
//! - 오른쪽 위 연필 버튼 = 편집 모드: 끌어서 옮기기, 오른쪽 아래 모서리로 크기 조절, ×로 삭제, 위젯 추가, 기본 배치로
//! - 웹 엔진을 쓰지 않고 UI로만 그린다 (새 탭에 웹 페이지 메모리가 들지 않는다)
//! - 시계는 분이 바뀔 때만 다시 그린다

use egui::{Align2, Color32, CornerRadius, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::command::HistoryView;
use crate::icons::{self, Icon};
use crate::tokens::{lerp, motion, radius};

pub const COLS: u8 = 12;
pub const ROWS: u8 = 8;
const GAP: f32 = 12.0;
const MAX_FAVORITES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetKind {
    Search,
    Date,
    Clock,
    Favorites,
    Memo,
    Todo,
}

impl WidgetKind {
    pub const ALL: [WidgetKind; 6] = [
        WidgetKind::Search,
        WidgetKind::Date,
        WidgetKind::Clock,
        WidgetKind::Favorites,
        WidgetKind::Memo,
        WidgetKind::Todo,
    ];

    pub fn id(self) -> &'static str {
        match self {
            WidgetKind::Search => "search",
            WidgetKind::Date => "date",
            WidgetKind::Clock => "clock",
            WidgetKind::Favorites => "favorites",
            WidgetKind::Memo => "memo",
            WidgetKind::Todo => "todo",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == s)
    }

    pub fn name(self) -> &'static str {
        match self {
            WidgetKind::Search => "검색",
            WidgetKind::Date => "날짜",
            WidgetKind::Clock => "시계",
            WidgetKind::Favorites => "즐겨찾기",
            WidgetKind::Memo => "메모",
            WidgetKind::Todo => "할 일",
        }
    }

    /// (기본, 최소, 최대) 크기 (칸)
    fn sizes(self) -> ((u8, u8), (u8, u8), (u8, u8)) {
        match self {
            WidgetKind::Search => ((7, 2), (4, 2), (12, 3)),
            WidgetKind::Date => ((3, 2), (2, 2), (4, 3)),
            WidgetKind::Clock => ((3, 2), (2, 2), (5, 3)),
            WidgetKind::Favorites => ((3, 3), (2, 2), (6, 4)),
            WidgetKind::Memo => ((3, 3), (2, 2), (6, 6)),
            WidgetKind::Todo => ((3, 3), (2, 2), (6, 6)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Widget {
    pub kind: WidgetKind,
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Favorite {
    pub url: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Todo {
    pub done: bool,
    pub text: String,
}

/// 공간 하나의 대시보드 (배치와 위젯 내용)
#[derive(Clone, Debug, PartialEq)]
pub struct Dashboard {
    pub widgets: Vec<Widget>,
    pub favorites: Vec<Favorite>,
    pub memo: String,
    pub todos: Vec<Todo>,
}

impl Default for Dashboard {
    /// 기본 배치: 날짜(왼쪽 위), 검색(왼쪽 아래), 즐겨찾기(오른쪽 아래, 검색과 아래 끝을 맞춤)
    fn default() -> Self {
        let w = |kind, x, y, w, h| Widget { kind, x, y, w, h };
        Dashboard {
            widgets: vec![
                w(WidgetKind::Date, 0, 0, 3, 2),
                w(WidgetKind::Search, 0, 6, 7, 2),
                w(WidgetKind::Favorites, 9, 5, 3, 3),
            ],
            favorites: Vec::new(),
            memo: String::new(),
            todos: Vec::new(),
        }
    }
}

impl Dashboard {
    /// `skip`번째 위젯을 빼고, (x, y, w, h)가 격자 안이며 다른 위젯과 겹치지 않는가
    pub fn fits(&self, skip: Option<usize>, x: i32, y: i32, w: i32, h: i32) -> bool {
        if x < 0 || y < 0 || w < 1 || h < 1 || x + w > COLS as i32 || y + h > ROWS as i32 {
            return false;
        }
        self.widgets.iter().enumerate().filter(|(i, _)| Some(*i) != skip).all(|(_, o)| {
            let (ox, oy, ow, oh) = (o.x as i32, o.y as i32, o.w as i32, o.h as i32);
            x + w <= ox || ox + ow <= x || y + h <= oy || oy + oh <= y
        })
    }

    /// 빈 자리를 찾아 위젯을 더한다. 자리가 없으면 false
    pub fn add(&mut self, kind: WidgetKind) -> bool {
        let ((w, h), (mw, mh), _) = kind.sizes();
        for (w, h) in [(w, h), (mw, mh)] {
            for y in 0..=(ROWS - h) {
                for x in 0..=(COLS - w) {
                    if self.fits(None, x as i32, y as i32, w as i32, h as i32) {
                        self.widgets.push(Widget { kind, x, y, w, h });
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn has(&self, kind: WidgetKind) -> bool {
        self.widgets.iter().any(|w| w.kind == kind)
    }

    pub fn add_favorite(&mut self, url: &str, title: &str) -> bool {
        if url.is_empty() || self.favorites.iter().any(|f| f.url == url) || self.favorites.len() >= MAX_FAVORITES {
            return false;
        }
        self.favorites.push(Favorite { url: url.into(), title: title.into() });
        true
    }

    /// 설정 파일에 넣을 줄들 (`키=값`)
    pub fn to_lines(&self) -> Vec<String> {
        let mut v = vec!["dash=1".to_string()];
        for w in &self.widgets {
            v.push(format!("dash.widget={},{},{},{},{}", w.kind.id(), w.x, w.y, w.w, w.h));
        }
        for f in &self.favorites {
            v.push(format!("dash.fav={}\t{}", one_line(&f.url), one_line(&f.title)));
        }
        if !self.memo.is_empty() {
            v.push(format!("dash.memo={}", escape(&self.memo)));
        }
        for t in &self.todos {
            v.push(format!("dash.todo={}|{}", if t.done { 1 } else { 0 }, one_line(&t.text)));
        }
        v
    }

    /// 설정 파일의 한 줄을 읽는다. `dash=1`을 만나면 기본 배치를 비우고 저장된 것으로 채운다
    pub fn apply_line(&mut self, key: &str, value: &str) -> bool {
        match key {
            "dash" => {
                *self = Dashboard { widgets: Vec::new(), ..Dashboard::default() };
                self.favorites.clear();
            }
            "dash.widget" => {
                let p: Vec<&str> = value.split(',').collect();
                if let [k, x, y, w, h] = p[..]
                    && let Some(kind) = WidgetKind::from_id(k)
                    && let (Ok(x), Ok(y), Ok(w), Ok(h)) =
                        (x.parse::<u8>(), y.parse::<u8>(), w.parse::<u8>(), h.parse::<u8>())
                    && self.fits(None, x as i32, y as i32, w as i32, h as i32)
                {
                    self.widgets.push(Widget { kind, x, y, w, h });
                }
            }
            "dash.fav" => {
                let (url, title) = value.split_once('\t').unwrap_or((value, ""));
                self.add_favorite(url.trim(), title.trim());
            }
            "dash.memo" => self.memo = unescape(value),
            "dash.todo" => {
                let (d, text) = value.split_once('|').unwrap_or(("0", value));
                if !text.trim().is_empty() {
                    self.todos.push(Todo { done: d == "1", text: text.to_string() });
                }
            }
            _ => return false,
        }
        true
    }
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r', '\t'], " ")
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// 대시보드가 쓰는 현지 시각 (앱이 채운다)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalTime {
    pub month: u32,
    pub day: u32,
    /// 0 = 월요일
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

pub fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=10 => "좋은 아침이에요",
        11..=16 => "좋은 오후예요",
        17..=21 => "좋은 저녁이에요",
        _ => "편안한 밤 보내세요",
    }
}

const WEEKDAYS: [&str; 7] = ["월요일", "화요일", "수요일", "목요일", "금요일", "토요일", "일요일"];

/// 대시보드 화면 상태 (편집 중인지, 끄는 중인 위젯 등)
#[derive(Default)]
pub struct DashUi {
    pub edit: bool,
    drag: Option<Drag>,
    gallery: bool,
    todo_input: String,
    notice: Option<(String, f64)>,
}

#[derive(Clone, Copy)]
struct Drag {
    index: usize,
    resize: bool,
    orig: Widget,
    /// 마지막으로 계산한 놓을 자리와 그 자리가 비었는지 (손을 떼면 이것을 적용)
    target: Option<(i32, i32, i32, i32, bool)>,
    /// 누른 뒤 움직인 거리 (카드가 마우스를 따라가게)
    delta: egui::Vec2,
}

/// 대시보드가 앱에 알리는 것
#[derive(Default, Debug, PartialEq)]
pub struct DashOut {
    /// 검색 위젯 자리 (팔레트를 여기에 붙여 연다)
    pub search: Option<Rect>,
    /// 팔레트를 연다 (미리 채울 글)
    pub open_palette: Option<String>,
    pub navigate: Option<String>,
    /// 저장할 것이 바뀌었다
    pub changed: bool,
}

/// 위젯의 화면 위치
fn cell_rect(area: Rect, x: i32, y: i32, w: i32, h: i32) -> Rect {
    let cw = (area.width() - GAP * (COLS as f32 - 1.0)) / COLS as f32;
    let ch = (area.height() - GAP * (ROWS as f32 - 1.0)) / ROWS as f32;
    let x0 = area.min.x + x as f32 * (cw + GAP);
    let y0 = area.min.y + y as f32 * (ch + GAP);
    Rect::from_min_size(pos2(x0, y0), vec2(w as f32 * cw + (w - 1) as f32 * GAP, h as f32 * ch + (h - 1) as f32 * GAP))
}

fn cell_step(area: Rect) -> egui::Vec2 {
    vec2(
        (area.width() - GAP * (COLS as f32 - 1.0)) / COLS as f32 + GAP,
        (area.height() - GAP * (ROWS as f32 - 1.0)) / ROWS as f32 + GAP,
    )
}

/// 즐겨찾기 아이콘 색: 주소마다 다른 색상, 밝기는 테마에 맞춤
fn site_color(url: &str, dark: bool) -> Color32 {
    let h = url.bytes().fold(2166136261u32, |a, b| (a ^ b as u32).wrapping_mul(16777619));
    let hue = (h % 360) as f64;
    let lch = eve_theme::Oklch::new(if dark { 0.55 } else { 0.62 }, 0.12, hue).to_rgb();
    Color32::from_rgb(lch.0, lch.1, lch.2)
}

fn site_letter(url: &str, title: &str) -> String {
    let host = url.split("://").nth(1).unwrap_or(url).trim_start_matches("www.");
    let src = if host.is_empty() { title } else { host };
    src.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "·".into())
}

fn site_name(url: &str, title: &str) -> String {
    if !title.trim().is_empty() {
        return title.trim().to_string();
    }
    let host = url.split("://").nth(1).unwrap_or(url).trim_start_matches("www.");
    host.split(['/', '.']).next().unwrap_or(host).to_string()
}

/// 대시보드를 그린다
pub fn draw(
    ui: &mut Ui,
    lk: &Look,
    st: &mut DashUi,
    d: &mut Dashboard,
    rect: Rect,
    now: LocalTime,
    recent: &[HistoryView],
) -> DashOut {
    let mut out = DashOut::default();
    let mut area =
        rect.shrink2(vec2((rect.width() * 0.04).clamp(16.0, 40.0), (rect.height() * 0.05).clamp(16.0, 40.0)));
    if st.edit {
        // 아래 도구 줄 자리를 비운다
        area.max.y = area.max.y.min(rect.max.y - 72.0);
    }
    let time = ui.input(|i| i.time);

    // 시계는 다음 분에 다시 그린다
    let wait = 60u64.saturating_sub(now.second as u64).max(1);
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(wait));

    // 편집 모드: 격자 칸을 점선으로
    if st.edit {
        let p = ui.painter();
        for y in 0..ROWS as i32 {
            for x in 0..COLS as i32 {
                let r = cell_rect(area, x, y, 1, 1);
                p.rect_stroke(r, 6.0_f32, Stroke::new(1.0_f32, lk.edge_strong.gamma_multiply(0.6)), StrokeKind::Inside);
            }
        }
    }

    let step = cell_step(area);
    let mut remove = None;
    for i in 0..d.widgets.len() {
        let w = d.widgets[i];
        let r = cell_rect(area, w.x as i32, w.y as i32, w.w as i32, w.h as i32);
        let dragging = st.drag.is_some_and(|g| g.index == i);
        let p = ui.painter().clone();
        let r = match st.drag {
            // 옮기는 중이면 카드가 마우스를 따라온다
            Some(g) if dragging && !g.resize => r.translate(g.delta),
            _ if dragging => r.translate(vec2(0.0, -2.0)),
            _ => r,
        };
        lk.card(&p, r, radius::panel(), if dragging { Depth::Float } else { Depth::Panel });
        if st.edit {
            // 끌어 옮기기 (카드 전체), 크기 조절 (오른쪽 아래), 삭제 (오른쪽 위)
            let grip = Rect::from_min_size(r.max - vec2(22.0, 22.0), vec2(20.0, 20.0));
            let close = Rect::from_min_size(pos2(r.max.x - 30.0, r.min.y + 6.0), vec2(24.0, 24.0));
            let body = ui.interact(r, Id::unique(("eve-dash-move", i)), Sense::drag());
            let gr = ui.interact(grip, Id::unique(("eve-dash-size", i)), Sense::drag());
            let cr = ui.interact(close, Id::unique(("eve-dash-del", i)), Sense::click());
            p.text(r.center(), Align2::CENTER_CENTER, w.kind.name(), crate::tokens::font(14.0), lk.text_dim);
            for k in 0..3 {
                let o = 4.0 + k as f32 * 4.0;
                p.line_segment(
                    [pos2(grip.max.x - o, grip.max.y - 2.0), pos2(grip.max.x - 2.0, grip.max.y - o)],
                    Stroke::new(1.2_f32, lk.text_faint),
                );
            }
            p.rect_filled(close, 12.0_f32, if cr.hovered() { lk.selected } else { lk.hover });
            icons::paint(&p, close.shrink(6.0), Icon::Close, lk.text_dim);
            if cr.on_hover_text("위젯 삭제").clicked() {
                remove = Some(i);
            }
            for (resp, resize) in [(gr, true), (body, false)] {
                if resp.drag_started() && st.drag.is_none() {
                    st.drag = Some(Drag { index: i, resize, orig: w, target: None, delta: egui::Vec2::ZERO });
                }
            }
        } else {
            widget_body(ui, lk, st, d, i, r, now, recent, time, &mut out);
        }
    }

    // 끄는 중: 놓을 자리 표시 (겹치면 빨갛게)
    let down = ui.input(|i| i.pointer.any_down());
    if let Some(g) = st.drag.as_mut()
        && down
    {
        g.delta =
            ui.input(|i| i.pointer.press_origin().zip(i.pointer.latest_pos()).map(|(a, b)| b - a).unwrap_or_default());
        ui.ctx().request_repaint();
    }
    if let Some(g) = st.drag {
        let delta = g.delta;
        let (dx, dy) = ((delta.x / step.x).round() as i32, (delta.y / step.y).round() as i32);
        let o = g.orig;
        let (_, (minw, minh), (maxw, maxh)) = o.kind.sizes();
        let (x, y, w, h) = if g.resize {
            (
                o.x as i32,
                o.y as i32,
                (o.w as i32 + dx).clamp(minw as i32, maxw as i32),
                (o.h as i32 + dy).clamp(minh as i32, maxh as i32),
            )
        } else {
            (o.x as i32 + dx, o.y as i32 + dy, o.w as i32, o.h as i32)
        };
        let ok = d.fits(Some(g.index), x, y, w, h);
        if let Some(dr) = st.drag.as_mut() {
            dr.target = Some((x, y, w, h, ok));
        }
        let target = cell_rect(area, x, y, w, h);
        let color = if ok { lk.accent } else { Color32::from_rgb(0xE5, 0x48, 0x4D) };
        ui.painter().rect_filled(target, radius::panel(), color.gamma_multiply(0.18));
        ui.painter().rect_stroke(target, radius::panel(), Stroke::new(2.0_f32, color), StrokeKind::Inside);
        if !down {
            if let Some((x, y, w, h, true)) = st.drag.and_then(|g| g.target)
                && g.index < d.widgets.len()
            {
                let wd = &mut d.widgets[g.index];
                (wd.x, wd.y, wd.w, wd.h) = (x as u8, y as u8, w as u8, h as u8);
                out.changed = true;
            }
            st.drag = None;
        }
    }
    if let Some(i) = remove {
        d.widgets.remove(i);
        out.changed = true;
    }

    edit_controls(ui, lk, st, d, rect, time, &mut out);
    out
}

#[allow(clippy::too_many_arguments)]
fn widget_body(
    ui: &mut Ui,
    lk: &Look,
    st: &mut DashUi,
    d: &mut Dashboard,
    i: usize,
    r: Rect,
    now: LocalTime,
    recent: &[HistoryView],
    _time: f64,
    out: &mut DashOut,
) {
    let w = d.widgets[i];
    let p = ui.painter().clone();
    let pad = 16.0;
    match w.kind {
        WidgetKind::Date => {
            let big = (r.height() * 0.36).clamp(28.0, 64.0);
            p.text(
                r.min + vec2(pad, pad),
                Align2::LEFT_TOP,
                WEEKDAYS[(now.weekday % 7) as usize],
                crate::tokens::font(13.0),
                lk.text_dim,
            );
            p.text(
                pos2(r.min.x + pad, r.center().y + 2.0),
                Align2::LEFT_CENTER,
                now.day.to_string(),
                crate::tokens::font(big),
                lk.text,
            );
            p.text(
                pos2(r.min.x + pad, r.max.y - pad),
                Align2::LEFT_BOTTOM,
                format!("{}월 · {:02}:{:02}", now.month, now.hour, now.minute),
                crate::tokens::font(13.0),
                lk.text_dim,
            );
        }
        WidgetKind::Clock => {
            let big = (r.height() * 0.42).clamp(28.0, 72.0).min(r.width() * 0.28);
            p.text(
                r.center() - vec2(0.0, 6.0),
                Align2::CENTER_CENTER,
                format!("{:02}:{:02}", now.hour, now.minute),
                crate::tokens::mono(big),
                lk.text,
            );
            p.text(
                pos2(r.center().x, r.max.y - pad),
                Align2::CENTER_BOTTOM,
                if now.hour < 12 { "오전" } else { "오후" },
                crate::tokens::font(12.0),
                lk.text_faint,
            );
        }
        WidgetKind::Search => {
            let bh = 44.0;
            let bx = Rect::from_min_max(pos2(r.min.x + pad, r.max.y - pad - bh), pos2(r.max.x - pad, r.max.y - pad));
            p.text(
                pos2(r.min.x + pad, (r.min.y + bx.min.y) / 2.0),
                Align2::LEFT_CENTER,
                greeting(now.hour),
                crate::tokens::font(20.0),
                lk.text,
            );
            let resp = ui.interact(bx, Id::unique(("eve-dash-search", i)), Sense::click());
            let h =
                ui.ctx().animate_bool_with_time(Id::unique(("eve-dash-search-h", i)), resp.hovered(), motion::color());
            p.rect_filled(bx, CornerRadius::same(radius::control() + 2), lerp(lk.hover, lk.selected, h));
            p.rect_stroke(
                bx,
                CornerRadius::same(radius::control() + 2),
                Stroke::new(1.0_f32, lk.edge_strong),
                StrokeKind::Inside,
            );
            icons::paint(
                &p,
                Rect::from_min_size(bx.min + vec2(14.0, 13.0), vec2(18.0, 18.0)),
                Icon::Search,
                lk.text_faint,
            );
            p.text(
                pos2(bx.min.x + 42.0, bx.center().y),
                Align2::LEFT_CENTER,
                "검색하거나 주소를 입력하세요",
                crate::tokens::font(14.0),
                lk.text_faint,
            );
            let key = if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl+K" };
            p.text(
                pos2(bx.max.x - 14.0, bx.center().y),
                Align2::RIGHT_CENTER,
                key,
                crate::tokens::font(12.0),
                lk.text_faint,
            );
            out.search = Some(bx);
            if resp.on_hover_cursor(egui::CursorIcon::Text).clicked() {
                out.open_palette = Some(String::new());
            }
        }
        WidgetKind::Favorites => favorites(ui, lk, d, i, r, recent, out),
        WidgetKind::Memo => {
            p.text(r.min + vec2(pad, 12.0), Align2::LEFT_TOP, "메모", crate::tokens::font(12.0), lk.text_faint);
            let er = Rect::from_min_max(r.min + vec2(pad - 4.0, 32.0), r.max - vec2(pad - 4.0, 10.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(er));
            let resp = child.add_sized(
                er.size(),
                egui::TextEdit::multiline(&mut d.memo)
                    .id(Id::unique(("eve-dash-memo", i)))
                    .frame(egui::Frame::NONE)
                    .font(crate::tokens::font(14.0))
                    .text_color(lk.text)
                    .hint_text("떠오른 생각을 적어 두세요"),
            );
            if resp.changed() {
                out.changed = true;
            }
        }
        WidgetKind::Todo => todo(ui, lk, st, d, i, r, out),
    }
}

#[allow(clippy::needless_range_loop)] // 마지막 칸은 항목이 아니라 "추가" 버튼
fn favorites(ui: &mut Ui, lk: &Look, d: &mut Dashboard, i: usize, r: Rect, recent: &[HistoryView], out: &mut DashOut) {
    let pad = 16.0;
    let suggested = d.favorites.is_empty();
    let items: Vec<Favorite> = if suggested {
        recent.iter().map(|h| Favorite { url: h.url.clone(), title: h.title.clone() }).collect()
    } else {
        d.favorites.clone()
    };
    let p = ui.painter().clone();
    p.text(
        r.min + vec2(pad, 12.0),
        Align2::LEFT_TOP,
        if suggested { "최근 방문" } else { "즐겨찾기" },
        crate::tokens::font(12.0),
        lk.text_faint,
    );
    let inner = Rect::from_min_max(r.min + vec2(pad, 34.0), r.max - vec2(pad, pad));
    // 아이콘 크기는 위젯 크기에 맞춘다 (48px 기준, 이름 줄 포함)
    let icon = 44.0f32.min(inner.width() / 3.0 - 12.0).max(28.0);
    let cell = vec2(icon + 16.0, icon + 22.0);
    let cols = ((inner.width() + 4.0) / cell.x).floor().max(1.0) as usize;
    let rows = ((inner.height() + 4.0) / cell.y).floor().max(1.0) as usize;
    let slots = cols * rows;
    let gx = (inner.width() - cols as f32 * cell.x) / (cols as f32).max(1.0);
    let show_add = !suggested && d.favorites.len() < MAX_FAVORITES;
    let n = items.len().min(slots - usize::from(show_add && items.len() >= slots));
    let mut remove = None;
    for k in 0..(n + usize::from(show_add && n < slots)) {
        let (cx, cy) = (k % cols, k / cols);
        let origin = pos2(inner.min.x + cx as f32 * (cell.x + gx) + gx / 2.0, inner.min.y + cy as f32 * cell.y);
        let tile = Rect::from_min_size(origin + vec2((cell.x - icon) / 2.0, 0.0), vec2(icon, icon));
        let hit = Rect::from_min_size(origin, cell);
        let id = Id::unique(("eve-fav", i, k));
        let resp = ui.interact(hit, id, Sense::click());
        let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), motion::color());
        // 올리면 2px 떠오르고, 누르면 96%
        let press = if resp.is_pointer_button_down_on() { 0.96 } else { 1.0 };
        let t = Rect::from_center_size(tile.center() - vec2(0.0, 2.0 * h), tile.size() * press);
        if k == n {
            p.rect_stroke(t, 12.0_f32, Stroke::new(1.0_f32, lerp(lk.edge_strong, lk.accent, h)), StrokeKind::Inside);
            icons::paint(&p, Rect::from_center_size(t.center(), vec2(18.0, 18.0)), Icon::Plus, lk.text_faint);
            if resp.on_hover_text("즐겨찾기 추가").clicked() {
                out.open_palette = Some("즐겨찾기 ".into());
            }
            continue;
        }
        let f = &items[k];
        p.rect_filled(t, 12.0_f32, site_color(&f.url, lk.dark));
        p.text(
            t.center(),
            Align2::CENTER_CENTER,
            site_letter(&f.url, &f.title),
            crate::tokens::font(icon * 0.42),
            Color32::WHITE,
        );
        let name_r = Rect::from_min_max(pos2(hit.min.x, t.max.y + 2.0), pos2(hit.max.x, hit.max.y));
        let name = elide(&p, &site_name(&f.url, &f.title), &crate::tokens::font(11.0), name_r.width() - 4.0);
        p.text(
            pos2(name_r.center().x, name_r.min.y + 1.0),
            Align2::CENTER_TOP,
            name,
            crate::tokens::font(11.0),
            lk.text_dim,
        );
        let resp = resp.on_hover_text(&f.url);
        if resp.clicked() {
            out.navigate = Some(f.url.clone());
        }
        if !suggested {
            resp.context_menu(|ui| {
                if ui.button("즐겨찾기에서 빼기").clicked() {
                    remove = Some(k);
                    ui.close();
                }
            });
        } else {
            resp.context_menu(|ui| {
                if ui.button("즐겨찾기에 추가").clicked() {
                    d.add_favorite(&f.url, &f.title);
                    out.changed = true;
                    ui.close();
                }
            });
        }
    }
    if items.is_empty() && !show_add {
        p.text(
            inner.center(),
            Align2::CENTER_CENTER,
            "방문한 곳이 여기에 보입니다",
            crate::tokens::font(12.0),
            lk.text_faint,
        );
    }
    if let Some(k) = remove {
        d.favorites.remove(k);
        out.changed = true;
    }
}

/// 폭에 안 들어가면 뒤를 줄이고 "…"를 붙인다
fn elide(p: &egui::Painter, text: &str, font: &egui::FontId, max_w: f32) -> String {
    let width = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x;
    if width(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let t: String = chars[..n].iter().collect::<String>() + "…";
        if width(&t) <= max_w {
            return t;
        }
    }
    "…".into()
}

fn todo(ui: &mut Ui, lk: &Look, st: &mut DashUi, d: &mut Dashboard, i: usize, r: Rect, out: &mut DashOut) {
    let pad = 16.0;
    let p = ui.painter().clone();
    let left = d.todos.iter().filter(|t| !t.done).count();
    p.text(
        r.min + vec2(pad, 12.0),
        Align2::LEFT_TOP,
        format!("할 일 · {left}"),
        crate::tokens::font(12.0),
        lk.text_faint,
    );
    let row_h = 28.0;
    let input_r = Rect::from_min_max(pos2(r.min.x + pad, r.max.y - pad - 28.0), pos2(r.max.x - pad, r.max.y - pad));
    let mut y = r.min.y + 34.0;
    let mut toggle = None;
    let mut remove = None;
    for (k, t) in d.todos.iter().enumerate() {
        if y + row_h > input_r.min.y - 4.0 {
            break;
        }
        let row = Rect::from_min_size(pos2(r.min.x + pad, y), vec2(r.width() - 2.0 * pad, row_h));
        let id = Id::unique(("eve-todo", i, k));
        let resp = ui.interact(row, id, Sense::click());
        let c = pos2(row.min.x + 9.0, row.center().y);
        if t.done {
            p.circle_filled(c, 7.0, lk.accent);
            p.line_segment([c + vec2(-3.0, 0.0), c + vec2(-0.5, 2.5)], Stroke::new(1.6_f32, lk.on_accent));
            p.line_segment([c + vec2(-0.5, 2.5), c + vec2(3.5, -2.5)], Stroke::new(1.6_f32, lk.on_accent));
        } else {
            p.circle_stroke(c, 6.5, Stroke::new(1.5_f32, if resp.hovered() { lk.accent } else { lk.text_faint }));
        }
        let tr = Rect::from_min_max(pos2(row.min.x + 26.0, row.min.y), pos2(row.max.x - 24.0, row.max.y));
        p.with_clip_rect(tr).text(
            pos2(tr.min.x, row.center().y),
            Align2::LEFT_CENTER,
            &t.text,
            crate::tokens::font(13.0),
            if t.done { lk.text_faint } else { lk.text },
        );
        if resp.hovered() {
            let x = Rect::from_center_size(pos2(row.max.x - 10.0, row.center().y), vec2(18.0, 18.0));
            let xr = ui.interact(x, id.with("x"), Sense::click());
            icons::paint(&p, x.shrink(3.0), Icon::Close, if xr.hovered() { lk.text } else { lk.text_faint });
            if xr.on_hover_text("지우기").clicked() {
                remove = Some(k);
                continue;
            }
        }
        if resp.clicked() {
            toggle = Some(k);
        }
        y += row_h;
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(input_r));
    p.rect_filled(input_r, CornerRadius::same(radius::control()), lk.hover);
    let edit = child.add_sized(
        input_r.size(),
        egui::TextEdit::singleline(&mut st.todo_input)
            .id(Id::unique(("eve-todo-input", i)))
            .frame(egui::Frame::NONE)
            .margin(vec2(10.0, 6.0))
            .font(crate::tokens::font(13.0))
            .text_color(lk.text)
            .hint_text("할 일 추가 (Enter)"),
    );
    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !st.todo_input.trim().is_empty() {
        d.todos.push(Todo { done: false, text: st.todo_input.trim().to_string() });
        st.todo_input.clear();
        edit.request_focus();
        out.changed = true;
    }
    if let Some(k) = toggle {
        d.todos[k].done = !d.todos[k].done;
        out.changed = true;
    }
    if let Some(k) = remove {
        d.todos.remove(k);
        out.changed = true;
    }
}

/// 오른쪽 위 연필 버튼, 편집 중에는 아래 가운데 도구 줄과 위젯 갤러리
fn edit_controls(ui: &mut Ui, lk: &Look, st: &mut DashUi, d: &mut Dashboard, rect: Rect, time: f64, out: &mut DashOut) {
    let p = ui.painter().clone();
    let pen = Rect::from_min_size(pos2(rect.max.x - 48.0, rect.min.y + 12.0), vec2(36.0, 36.0));
    if !st.edit {
        let near = ui.rect_contains_pointer(Rect::from_min_max(
            pos2(rect.max.x - 160.0, rect.min.y),
            pos2(rect.max.x, rect.min.y + 80.0),
        ));
        let t = ui.ctx().animate_bool_with_time(Id::unique("eve-dash-pen"), near, motion::short());
        let resp = ui.interact(pen, Id::unique("eve-dash-pen-btn"), Sense::click());
        p.circle_filled(pen.center(), 18.0, lk.hover.gamma_multiply(0.4 + 0.6 * t));
        icons::paint(&p, pen.shrink(10.0), Icon::Edit, lerp(lk.text_faint, lk.text, t));
        if resp.on_hover_text("대시보드 편집").clicked() {
            st.edit = true;
        }
        return;
    }

    // 도구 줄: 위젯 추가 · 기본 배치로 · 완료
    let labels = ["위젯 추가", "기본 배치로", "완료"];
    let font = crate::tokens::font(13.0);
    let widths: Vec<f32> =
        labels.iter().map(|l| p.layout_no_wrap(l.to_string(), font.clone(), lk.text).size().x + 28.0).collect();
    let total: f32 = widths.iter().sum::<f32>() + 8.0 * 2.0 + 16.0;
    let bar = Rect::from_center_size(pos2(rect.center().x, rect.max.y - 40.0), vec2(total, 44.0));
    lk.card(&p, bar, 22, Depth::Float);
    let mut x = bar.min.x + 8.0;
    for (k, (label, w)) in labels.iter().zip(&widths).enumerate() {
        let b = Rect::from_min_size(pos2(x, bar.min.y + 6.0), vec2(*w, 32.0));
        let resp = ui.interact(b, Id::unique(("eve-dash-tool", k)), Sense::click());
        let primary = k == 2;
        let fill = if primary {
            lk.accent
        } else if resp.hovered() {
            lk.selected
        } else {
            Color32::TRANSPARENT
        };
        p.rect_filled(b, 16.0_f32, fill);
        p.text(b.center(), Align2::CENTER_CENTER, *label, font.clone(), if primary { lk.on_accent } else { lk.text });
        if resp.clicked() {
            match k {
                0 => st.gallery = !st.gallery,
                1 => {
                    let keep = (d.favorites.clone(), d.memo.clone(), d.todos.clone());
                    *d = Dashboard::default();
                    (d.favorites, d.memo, d.todos) = keep;
                    out.changed = true;
                }
                _ => {
                    st.edit = false;
                    st.gallery = false;
                }
            }
        }
        x += w + 8.0;
    }

    if st.gallery {
        let kinds: Vec<WidgetKind> = WidgetKind::ALL.into_iter().filter(|k| !d.has(*k)).collect();
        let h = 44.0 + kinds.len().max(1) as f32 * 36.0;
        let g = Rect::from_min_size(pos2(bar.min.x, bar.min.y - 8.0 - h), vec2(bar.width().max(220.0), h));
        lk.card(&p, g, radius::float(), Depth::Float);
        p.text(g.min + vec2(16.0, 14.0), Align2::LEFT_TOP, "위젯 추가", crate::tokens::font(12.0), lk.text_faint);
        if kinds.is_empty() {
            p.text(
                pos2(g.min.x + 16.0, g.min.y + 56.0),
                Align2::LEFT_CENTER,
                "모든 위젯이 이미 있습니다",
                font.clone(),
                lk.text_dim,
            );
        }
        for (k, kind) in kinds.iter().enumerate() {
            let row = Rect::from_min_size(
                pos2(g.min.x + 8.0, g.min.y + 38.0 + k as f32 * 36.0),
                vec2(g.width() - 16.0, 34.0),
            );
            let resp = ui.interact(row, Id::unique(("eve-dash-add", k)), Sense::click());
            if resp.hovered() {
                p.rect_filled(row, CornerRadius::same(radius::control()), lk.selected);
            }
            let ((w, h), _, _) = kind.sizes();
            p.text(pos2(row.min.x + 10.0, row.center().y), Align2::LEFT_CENTER, kind.name(), font.clone(), lk.text);
            p.text(
                pos2(row.max.x - 10.0, row.center().y),
                Align2::RIGHT_CENTER,
                format!("{w}×{h}"),
                crate::tokens::font(11.0),
                lk.text_faint,
            );
            if resp.clicked() {
                if d.add(*kind) {
                    out.changed = true;
                    st.gallery = false;
                } else {
                    st.notice = Some(("빈 자리가 없습니다. 다른 위젯을 줄이거나 지운 뒤 다시 추가하세요".into(), time));
                }
            }
        }
    }
    if let Some((msg, at)) = &st.notice {
        if time - at < 4.0 {
            let g = p.layout_no_wrap(msg.clone(), crate::tokens::font(13.0), lk.text);
            let r = Rect::from_center_size(pos2(rect.center().x, bar.min.y - 28.0), g.size() + vec2(32.0, 20.0));
            lk.card(&p, r, 18, Depth::Float);
            p.galley(r.min + vec2(16.0, 10.0), g, lk.text);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        } else {
            st.notice = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_layout_fits_and_aligns() {
        let d = Dashboard::default();
        for (i, w) in d.widgets.iter().enumerate() {
            assert!(d.fits(Some(i), w.x as i32, w.y as i32, w.w as i32, w.h as i32), "{w:?}");
        }
        let s = d.widgets.iter().find(|w| w.kind == WidgetKind::Search).unwrap();
        let f = d.widgets.iter().find(|w| w.kind == WidgetKind::Favorites).unwrap();
        assert_eq!(s.y + s.h, f.y + f.h, "검색과 즐겨찾기는 아래 끝을 맞춘다");
    }

    #[test]
    fn overlap_and_bounds() {
        let d = Dashboard::default();
        assert!(!d.fits(None, 1, 1, 2, 2), "날짜와 겹침");
        assert!(!d.fits(None, 11, 0, 2, 1), "격자 밖");
        assert!(d.fits(None, 4, 0, 3, 2));
    }

    #[test]
    fn add_finds_space_or_refuses() {
        let mut d = Dashboard::default();
        assert!(d.add(WidgetKind::Memo));
        assert!(d.add(WidgetKind::Todo));
        assert!(d.add(WidgetKind::Clock));
        let mut full = Dashboard {
            widgets: vec![Widget { kind: WidgetKind::Memo, x: 0, y: 0, w: 12, h: 8 }],
            ..Dashboard::default()
        };
        assert!(!full.add(WidgetKind::Todo));
    }

    #[test]
    fn round_trip_lines() {
        let mut d = Dashboard::default();
        d.add(WidgetKind::Todo);
        d.add_favorite("https://github.com/", "GitHub");
        d.memo = "첫 줄\n둘째 줄 \\ 끝".into();
        d.todos.push(Todo { done: true, text: "빨래".into() });
        let mut back = Dashboard::default();
        for l in d.to_lines() {
            let (k, v) = l.split_once('=').unwrap();
            assert!(back.apply_line(k, v));
        }
        assert_eq!(back, d);
        // 모두 지운 대시보드도 그대로 돌아온다 (기본 배치로 되돌아가지 않음)
        let empty = Dashboard { widgets: vec![], ..Dashboard::default() };
        let mut back = Dashboard::default();
        for l in empty.to_lines() {
            let (k, v) = l.split_once('=').unwrap();
            back.apply_line(k, v);
        }
        assert!(back.widgets.is_empty());
    }

    #[test]
    fn favorites_limits() {
        let mut d = Dashboard::default();
        assert!(d.add_favorite("https://a.test/", ""));
        assert!(!d.add_favorite("https://a.test/", "중복"));
        for i in 0..20 {
            d.add_favorite(&format!("https://{i}.test/"), "");
        }
        assert_eq!(d.favorites.len(), MAX_FAVORITES);
        assert_eq!(site_letter("https://www.github.com/x", ""), "G");
        assert_eq!(site_name("https://news.ycombinator.com/", ""), "news");
    }

    #[test]
    fn greetings_cover_the_day() {
        assert_eq!(greeting(7), "좋은 아침이에요");
        assert_eq!(greeting(13), "좋은 오후예요");
        assert_eq!(greeting(19), "좋은 저녁이에요");
        assert_eq!(greeting(2), "편안한 밤 보내세요");
    }
}
