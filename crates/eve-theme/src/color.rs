//! 색 공간 변환: sRGB ↔ OKLab/OKLCH, 상대 휘도, WCAG 대비.

/// 8비트 sRGB 색.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }

    pub fn parse_hex(s: &str) -> Option<Rgb> {
        let s = s.trim().trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let v = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
        Some(Rgb(v(0)?, v(2)?, v(4)?))
    }

    /// `self`를 비율 `t`(0~1)만큼, `other`를 나머지만큼 섞는다.
    pub fn mix(self, other: Rgb, t: f64) -> Rgb {
        let m = |a: u8, b: u8| (a as f64 * t + b as f64 * (1.0 - t)).round().clamp(0.0, 255.0) as u8;
        Rgb(m(self.0, other.0), m(self.1, other.1), m(self.2, other.2))
    }

    pub const WHITE: Rgb = Rgb(255, 255, 255);
    pub const BLACK: Rgb = Rgb(0, 0, 0);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    /// 색상각 (도, 0~360)
    pub h: f64,
}

fn to_linear(c: f64) -> f64 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_gamma(c: f64) -> f64 {
    if c <= 0.0031308 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

impl From<Rgb> for Oklab {
    fn from(c: Rgb) -> Self {
        let (r, g, b) = (to_linear(c.0 as f64 / 255.0), to_linear(c.1 as f64 / 255.0), to_linear(c.2 as f64 / 255.0));
        let l = (0.4122214708 * r + 0.5363421583 * g + 0.0514359808 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        Oklab {
            l: 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            a: 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            b: 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
        }
    }
}

impl From<Oklab> for Oklch {
    fn from(c: Oklab) -> Self {
        Oklch { l: c.l, c: c.a.hypot(c.b), h: (c.b.atan2(c.a).to_degrees() + 360.0) % 360.0 }
    }
}

impl From<Rgb> for Oklch {
    fn from(c: Rgb) -> Self {
        Oklab::from(c).into()
    }
}

fn oklab_to_linear(l: f64, a: f64, b: f64) -> [f64; 3] {
    let l_ = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m_ = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s_ = (l - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    [
        4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_,
        -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_,
        -0.0041960863 * l_ - 0.7034186147 * m_ + 1.7076147010 * s_,
    ]
}

fn in_gamut(v: &[f64; 3]) -> bool {
    v.iter().all(|x| (-1e-4..=1.0 + 1e-4).contains(x))
}

impl Oklch {
    pub fn new(l: f64, c: f64, h: f64) -> Self {
        Oklch { l, c, h }
    }

    /// sRGB로 바꾼다. 표시할 수 없는 색이면 밝기와 색상각은 그대로 두고 채도만 줄인다.
    pub fn to_rgb(self) -> Rgb {
        let l = self.l.clamp(0.0, 1.0);
        let hr = self.h.to_radians();
        let at = |c: f64| oklab_to_linear(l, c * hr.cos(), c * hr.sin());
        let mut lin = at(self.c.max(0.0));
        if !in_gamut(&lin) {
            let (mut lo, mut hi) = (0.0, self.c.max(0.0));
            for _ in 0..24 {
                let mid = (lo + hi) / 2.0;
                if in_gamut(&at(mid)) { lo = mid } else { hi = mid }
            }
            lin = at(lo);
        }
        let q = |x: f64| (to_gamma(x.clamp(0.0, 1.0)).clamp(0.0, 1.0) * 255.0).round() as u8;
        Rgb(q(lin[0]), q(lin[1]), q(lin[2]))
    }
}

/// WCAG 상대 휘도.
pub fn luminance(c: Rgb) -> f64 {
    let f = |v: u8| to_linear(v as f64 / 255.0);
    0.2126 * f(c.0) + 0.7152 * f(c.1) + 0.0722 * f(c.2)
}

/// WCAG 대비 (1~21).
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let c = Rgb::parse_hex("#7DA3F0").unwrap();
        assert_eq!(c.hex(), "#7DA3F0");
        assert!(Rgb::parse_hex("#12").is_none());
    }

    #[test]
    fn oklch_round_trip_is_close() {
        for c in [Rgb(18, 20, 23), Rgb(125, 163, 240), Rgb(250, 140, 80), Rgb(255, 255, 255)] {
            let back = Oklch::from(c).to_rgb();
            let d = (back.0 as i32 - c.0 as i32).abs()
                + (back.1 as i32 - c.1 as i32).abs()
                + (back.2 as i32 - c.2 as i32).abs();
            assert!(d <= 3, "{c:?} -> {back:?}");
        }
    }

    #[test]
    fn contrast_reference_values() {
        assert!((contrast(Rgb::WHITE, Rgb::BLACK) - 21.0).abs() < 1e-9);
        assert!((contrast(Rgb::WHITE, Rgb::WHITE) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn out_of_gamut_is_clamped_by_chroma() {
        let c = Oklch::new(0.7, 0.5, 140.0).to_rgb();
        let back = Oklch::from(c);
        assert!((back.l - 0.7).abs() < 0.02, "lightness kept: {back:?}");
    }
}
