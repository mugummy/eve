//! 디자인 토큰 (`docs/design.md` 3·8장).

use egui::{Color32, CornerRadius, Stroke, Visuals};
use eve_theme::{Mode, Rgb, Theme};

/// 간격은 4의 배수만 쓴다.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

/// 모서리는 세 단계: 컨트롤 · 패널 · 떠 있는 창. 크기는 꾸미기의 "모서리" 값을 따른다
pub mod radius {
    use super::{Corners, style};

    fn pick(sharp: u8, normal: u8, round: u8) -> u8 {
        match style().corners {
            Corners::Sharp => sharp,
            Corners::Normal => normal,
            Corners::Round => round,
        }
    }
    pub fn control() -> u8 {
        pick(4, 8, 12)
    }
    pub fn panel() -> u8 {
        pick(6, 14, 20)
    }
    pub fn float() -> u8 {
        pick(6, 14, 22)
    }
    /// 웹 페이지 카드의 모서리
    pub fn page() -> f32 {
        pick(6, 12, 18) as f32
    }
}

/// 배치 치수
pub mod layout {
    pub const GAP: f32 = 8.0;
    pub const RAIL: f32 = 64.0;
    pub const SIDEBAR: f32 = 248.0;
    pub const STRIP: f32 = 44.0;
    pub const TAB_ROW: f32 = 32.0;
}

/// 시간 (초) — `docs/design.md` 14.2. 꾸미기의 "움직임" 값을 곱한다 (끔이면 0: 바로 바뀜)
pub mod motion {
    use super::{Motion, style};

    fn scale(t: f32) -> f32 {
        t * match style().motion {
            Motion::Off => 0.0,
            Motion::Fast => 0.6,
            Motion::Normal => 1.0,
            Motion::Slow => 1.6,
        }
    }
    pub fn color() -> f32 {
        scale(0.12)
    }
    pub fn short() -> f32 {
        scale(0.18)
    }
    pub fn medium() -> f32 {
        scale(0.24)
    }
}

/// 모서리 둥글기
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Corners {
    Sharp,
    #[default]
    Normal,
    Round,
}

/// 글자 크기
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSize {
    Small,
    #[default]
    Normal,
    Large,
}

/// 움직임 빠르기
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    Off,
    Fast,
    #[default]
    Normal,
    Slow,
}

/// 사용자가 바꿀 수 있는 디자인 값 (색은 공간마다 따로, 이것은 전체에 하나).
/// 공개된 값이라 업데이트로 화면 구조가 바뀌어도 꾸민 것이 깨지지 않는다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub corners: Corners,
    pub text: TextSize,
    pub motion: Motion,
    /// 반투명 유리 효과 (끄면 카드가 불투명한 단색)
    pub glass: bool,
    /// 배경 흐림 (px, 8~40)
    pub blur: u8,
    /// 자동 불투명도 위에 더할 % (0~40). 읽히는 최소값보다 투명하게는 못 만든다
    pub opacity: u8,
    /// 카드 위쪽 안쪽의 1px 밝은 선
    pub edge_light: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style::DEFAULT
    }
}

impl Style {
    pub const DEFAULT: Style = Style {
        corners: Corners::Normal,
        text: TextSize::Normal,
        motion: Motion::Normal,
        glass: true,
        blur: 24,
        opacity: 0,
        edge_light: true,
    };

    pub fn clamped(self) -> Style {
        Style { blur: self.blur.clamp(8, 40), opacity: self.opacity.min(40), ..self }
    }
}

static STYLE: std::sync::RwLock<Style> = std::sync::RwLock::new(Style::DEFAULT);

/// 디자인 값을 바꾼다 (범위 밖은 가까운 값으로). 다음 화면부터 적용된다
pub fn set_style(s: Style) {
    *STYLE.write().unwrap_or_else(|e| e.into_inner()) = s.clamped();
}

pub fn style() -> Style {
    *STYLE.read().unwrap_or_else(|e| e.into_inner())
}

fn text_scale(size: f32) -> f32 {
    let k = match style().text {
        TextSize::Small => 0.92,
        TextSize::Normal => 1.0,
        TextSize::Large => 1.08,
    };
    (size * k * 2.0).round() / 2.0
}

/// 글꼴 (꾸미기의 글자 크기를 따른다)
pub fn font(size: f32) -> egui::FontId {
    egui::FontId::proportional(text_scale(size))
}

/// 고정폭 글꼴 (꾸미기의 글자 크기를 따른다)
pub fn mono(size: f32) -> egui::FontId {
    egui::FontId::monospace(text_scale(size))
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
        let mut style = egui::Style::default();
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
            w.corner_radius = CornerRadius::same(radius::control());
        }
        v.window_corner_radius = CornerRadius::same(radius::float());
        style.visuals = v;
        style.spacing.item_spacing = egui::vec2(space::S, space::S);
        style.animation_time = motion::short();
        ctx.set_global_style(style);
    }
}

/// 두 색 사이를 `t`(0~1)만큼 옮긴다.
pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 디자인 값은 전역이라 바꾸는 시험끼리 겹치지 않게 잠근다
    pub(crate) static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn with_style<R>(s: Style, f: impl FnOnce() -> R) -> R {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        set_style(s);
        let r = f();
        set_style(Style::default());
        r
    }

    #[test]
    fn style_defaults_match_old_constants() {
        with_style(Style::default(), || {
            assert_eq!((radius::control(), radius::panel(), radius::float()), (8, 14, 14));
            assert_eq!(radius::page(), 12.0);
            assert_eq!((motion::color(), motion::short(), motion::medium()), (0.12, 0.18, 0.24));
            assert_eq!(font(13.0).size, 13.0);
            assert_eq!(mono(12.0).size, 12.0);
        });
    }

    #[test]
    fn style_changes_radius_motion_and_text() {
        let round = Style { corners: Corners::Round, ..Style::default() };
        with_style(round, || assert_eq!((radius::control(), radius::panel(), radius::float()), (12, 20, 22)));
        let sharp = Style { corners: Corners::Sharp, ..Style::default() };
        with_style(sharp, || assert_eq!((radius::control(), radius::page()), (4, 6.0)));
        let still = Style { motion: Motion::Off, ..Style::default() };
        with_style(still, || assert_eq!((motion::color(), motion::short(), motion::medium()), (0.0, 0.0, 0.0)));
        let big = Style { text: TextSize::Large, ..Style::default() };
        with_style(big, || assert_eq!(font(13.0).size, 14.0));
        let small = Style { text: TextSize::Small, ..Style::default() };
        with_style(small, || assert_eq!(font(13.0).size, 12.0));
    }

    #[test]
    fn style_clamps_out_of_range() {
        let s = Style { blur: 200, opacity: 99, ..Style::default() }.clamped();
        assert_eq!((s.blur, s.opacity), (40, 40));
        assert_eq!(Style { blur: 0, ..Style::default() }.clamped().blur, 8);
        // set_style도 범위를 지킨다
        with_style(Style { blur: 3, ..Style::default() }, || assert_eq!(style().blur, 8));
    }
}
