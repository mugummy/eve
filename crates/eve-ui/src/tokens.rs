//! 디자인 토큰 (`docs/design.md` 3·8장).

use egui::{Color32, CornerRadius, Stroke, Style, Visuals};
use eve_theme::{Mode, Rgb, Theme};

/// 간격은 4의 배수만 쓴다.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

/// 모서리는 세 단계: 컨트롤 · 패널 · 떠 있는 창
pub mod radius {
    pub const CONTROL: u8 = 8;
    pub const PANEL: u8 = 14;
    pub const FLOAT: u8 = 14;
}

/// 배치 치수
pub mod layout {
    pub const GAP: f32 = 8.0;
    pub const RAIL: f32 = 64.0;
    pub const SIDEBAR: f32 = 248.0;
    pub const STRIP: f32 = 44.0;
    pub const TAB_ROW: f32 = 32.0;
    /// 웹 페이지 카드의 모서리
    pub const PAGE_RADIUS: f32 = 12.0;
}

/// 시간 (초) — `docs/design.md` 14.2
pub mod motion {
    pub const COLOR: f32 = 0.12;
    pub const SHORT: f32 = 0.18;
    pub const MEDIUM: f32 = 0.24;
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub surface: Color32,
    pub float: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub edge: Color32,
    pub edge_strong: Color32,
    /// 마우스를 올렸을 때 깔리는 옅은 면
    pub hover: Color32,
    /// 선택된 항목의 면
    pub selected: Color32,
}

fn c(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

impl Palette {
    pub fn from_theme(t: &Theme) -> Self {
        let dark = t.mode == Mode::Dark;
        let ink = |a: u8| if dark { Color32::from_white_alpha(a) } else { Color32::from_rgba_unmultiplied(0, 0, 0, a) };
        Palette {
            dark,
            bg: c(t.bg),
            surface: c(t.surface),
            float: c(t.float),
            text: c(t.text),
            text_dim: c(t.text_dim),
            text_faint: c(t.text_faint),
            accent: c(t.accent),
            on_accent: c(t.on_accent),
            edge: ink(if dark { 18 } else { 20 }),
            edge_strong: ink(if dark { 33 } else { 41 }),
            hover: ink(if dark { 16 } else { 12 }),
            selected: ink(if dark { 30 } else { 20 }),
        }
    }

    /// 기본 테마 "먹"
    pub fn default_dark() -> Self {
        Self::from_theme(&eve_theme::generate(&eve_theme::builtin("ink").expect("기본 테마")))
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut style = Style::default();
        let mut v = if self.dark { Visuals::dark() } else { Visuals::light() };
        v.panel_fill = self.bg;
        v.window_fill = self.float;
        v.extreme_bg_color = self.surface;
        v.override_text_color = Some(self.text);
        v.selection.bg_fill = self.accent.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0_f32, self.accent);
        v.text_cursor.stroke = Stroke::new(2.0_f32, self.accent);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.edge);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(radius::CONTROL);
        }
        v.window_corner_radius = CornerRadius::same(radius::FLOAT);
        style.visuals = v;
        style.spacing.item_spacing = egui::vec2(space::S, space::S);
        style.animation_time = motion::SHORT;
        ctx.set_global_style(style);
    }
}

/// 두 색 사이를 `t`(0~1)만큼 옮긴다.
pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}
