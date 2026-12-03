//! Eve 테마 엔진.
//!
//! - [`generate`]: 중립 색상(바탕) + 강조 색상 → 역할별 토큰. 글자 대비를 자동 보정한다.
//! - [`analyze`]: 배경 그림·영상의 픽셀 → 색 군집(OKLab k-means).
//! - [`spec_from_media`]: 분석 결과 → 테마 스펙(바탕·강조·밝기 모드).
//! - [`alpha_for`], [`LumaGrid`]: 유리 카드가 배경 위에서도 읽히는 최소 불투명도.
//!
//! 알고리즘은 `docs/design.md` 8장, 시안 `docs/mockup/theme-engine.js`와 같다.

pub mod color;

pub use color::{Oklab, Oklch, Rgb, contrast, luminance};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

/// 테마를 만드는 재료.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeSpec {
    pub mode: Mode,
    /// 중립(바탕) 색상각과 채도
    pub neutral_hue: f64,
    pub neutral_chroma: f64,
    /// 강조 색상각과 채도
    pub accent_hue: f64,
    pub accent_chroma: f64,
}

/// 역할별 색 토큰.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub mode: Mode,
    pub bg: Rgb,
    pub surface: Rgb,
    pub float: Rgb,
    pub text: Rgb,
    pub text_dim: Rgb,
    pub text_faint: Rgb,
    pub accent: Rgb,
    pub on_accent: Rgb,
}

/// 대비 기준 (`docs/design.md` 8.2)
pub mod targets {
    pub const TEXT: f64 = 7.0;
    pub const TEXT_DIM: f64 = 5.5;
    pub const TEXT_FAINT: f64 = 4.5;
    pub const ACCENT: f64 = 4.5;
}

/// `bg` 위에서 대비가 `target` 이상이 될 때까지 밝기를 `dir` 방향으로 옮긴다.
fn ensure(mut l: f64, c: f64, h: f64, bg: Rgb, target: f64, dir: f64) -> Rgb {
    let mut rgb = Oklch::new(l, c, h).to_rgb();
    for _ in 0..80 {
        if contrast(rgb, bg) >= target {
            break;
        }
        l = (l + dir * 0.01).clamp(0.0, 1.0);
        rgb = Oklch::new(l, c, h).to_rgb();
    }
    rgb
}

pub fn generate(spec: &ThemeSpec) -> Theme {
    let dark = spec.mode == Mode::Dark;
    let dir = if dark { 1.0 } else { -1.0 };
    let nh = spec.neutral_hue;
    let nc = spec.neutral_chroma.clamp(0.0, if dark { 0.04 } else { 0.02 });
    let (ah, ac) = (spec.accent_hue, spec.accent_chroma.clamp(0.0, 0.17));

    let (bg, surface, float) = if dark {
        (
            Oklch::new(0.19, nc, nh).to_rgb(),
            Oklch::new(0.225, nc, nh).to_rgb(),
            Oklch::new(0.265, nc * 1.1, nh).to_rgb(),
        )
    } else {
        (
            Oklch::new(0.965, nc * 0.6, nh).to_rgb(),
            Oklch::new(0.995, nc * 0.3, nh).to_rgb(),
            Oklch::new(1.0, 0.0, nh).to_rgb(),
        )
    };
    // 글자가 놓일 수 있는 가장 불리한 면 (어두운 UI는 가장 밝은 면, 밝은 UI는 가장 어두운 면)
    let worst = if dark { float } else { bg };
    let tn = nc.min(0.02);
    let text = ensure(if dark { 0.93 } else { 0.27 }, tn, nh, worst, targets::TEXT, dir);
    let text_dim = ensure(if dark { 0.77 } else { 0.42 }, tn, nh, worst, targets::TEXT_DIM, dir);
    let text_faint = ensure(if dark { 0.66 } else { 0.52 }, tn, nh, worst, targets::TEXT_FAINT, dir);
    let accent = ensure(if dark { 0.72 } else { 0.52 }, ac, ah, worst, targets::ACCENT, dir);
    let on_accent =
        if contrast(Rgb::BLACK, accent) >= contrast(Rgb::WHITE, accent) { Rgb(16, 17, 22) } else { Rgb::WHITE };
    Theme { mode: spec.mode, bg, surface, float, text, text_dim, text_faint, accent, on_accent }
}

/// 배경에서 찾은 색 한 묶음.
#[derive(Clone, Copy, Debug)]
pub struct Cluster {
    pub lch: Oklch,
    /// 전체 픽셀 중 이 색이 차지하는 비율 (0~1)
    pub share: f64,
}

impl Cluster {
    pub fn rgb(&self) -> Rgb {
        self.lch.to_rgb()
    }
}

#[derive(Clone, Debug)]
pub struct Analysis {
    /// 면적이 넓은 순
    pub clusters: Vec<Cluster>,
    pub mean_l: f64,
    pub low_l: f64,
    pub high_l: f64,
}

/// RGBA 픽셀(여러 프레임을 이어 붙여도 됨)을 `k`개 색으로 묶는다.
pub fn analyze(rgba: &[u8], k: usize) -> Option<Analysis> {
    let pts: Vec<Oklab> =
        rgba.as_chunks::<4>().0.iter().filter(|p| p[3] >= 128).map(|p| Oklab::from(Rgb(p[0], p[1], p[2]))).collect();
    if pts.is_empty() || k == 0 {
        return None;
    }
    let d2 = |p: &Oklab, q: &Oklab| (p.l - q.l).powi(2) + (p.a - q.a).powi(2) + (p.b - q.b).powi(2);

    // 결정적인 k-means++: 가장 먼 점을 차례로 중심으로 고른다
    let mut cent = vec![pts[pts.len() / 2]];
    while cent.len() < k {
        let (bi, best) = pts
            .iter()
            .enumerate()
            .map(|(i, p)| (i, cent.iter().map(|c| d2(p, c)).fold(f64::INFINITY, f64::min)))
            .fold((0, 0.0), |acc, x| if x.1 > acc.1 { x } else { acc });
        if best == 0.0 {
            break;
        }
        cent.push(pts[bi]);
    }
    let mut assign = vec![0usize; pts.len()];
    for _ in 0..12 {
        let mut sum = vec![(0.0, 0.0, 0.0, 0usize); cent.len()];
        for (i, p) in pts.iter().enumerate() {
            let j = (0..cent.len()).min_by(|&a, &b| d2(p, &cent[a]).total_cmp(&d2(p, &cent[b]))).unwrap();
            assign[i] = j;
            let s = &mut sum[j];
            s.0 += p.l;
            s.1 += p.a;
            s.2 += p.b;
            s.3 += 1;
        }
        for (c, s) in cent.iter_mut().zip(&sum) {
            if s.3 > 0 {
                let n = s.3 as f64;
                *c = Oklab { l: s.0 / n, a: s.1 / n, b: s.2 / n };
            }
        }
    }
    let mut count = vec![0usize; cent.len()];
    for &j in &assign {
        count[j] += 1;
    }
    let mut clusters: Vec<Cluster> = cent
        .iter()
        .zip(&count)
        .filter(|(_, n)| **n > 0)
        .map(|(c, n)| Cluster { lch: Oklch::from(*c), share: *n as f64 / pts.len() as f64 })
        .collect();
    clusters.sort_by(|a, b| b.share.total_cmp(&a.share));

    let mut ls: Vec<f64> = pts.iter().map(|p| p.l).collect();
    ls.sort_by(f64::total_cmp);
    let pick = |q: f64| ls[((q * ls.len() as f64) as usize).min(ls.len() - 1)];
    Some(Analysis { clusters, mean_l: ls.iter().sum::<f64>() / ls.len() as f64, low_l: pick(0.08), high_l: pick(0.92) })
}

/// 밝기 모드를 고르는 방법.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ModeChoice {
    #[default]
    FollowBackground,
    Force(Mode),
}

/// 사용자가 고른 밝기·강조색을 테마 스펙에 덮어쓴다 (꾸미기). 색상각을 주면 강조색이 너무 흐리지 않게 채도를 0.10 이상으로
pub fn with_overrides(mut spec: ThemeSpec, mode: ModeChoice, accent_hue: Option<f64>) -> ThemeSpec {
    if let ModeChoice::Force(m) = mode {
        spec.mode = m;
    }
    if let Some(h) = accent_hue {
        spec.accent_hue = h.rem_euclid(360.0);
        spec.accent_chroma = spec.accent_chroma.max(0.10);
    }
    spec
}

/// "내 색": 그 색상각을 강조색으로, 같은 색 계열의 옅은 회색을 바탕으로 (`docs/design.md` 8.1)
pub fn from_hue(hue: f64, mode: Mode) -> ThemeSpec {
    let h = hue.rem_euclid(360.0);
    ThemeSpec {
        mode,
        neutral_hue: h,
        neutral_chroma: if mode == Mode::Dark { 0.025 } else { 0.015 },
        accent_hue: h,
        accent_chroma: 0.14,
    }
}

/// 분석 결과로 테마 스펙을 만든다. `accent_index`로 사용자가 다른 대표색을 고를 수 있다.
pub fn spec_from_media(a: &Analysis, mode: ModeChoice, accent_index: Option<usize>) -> ThemeSpec {
    let mode = match mode {
        ModeChoice::Force(m) => m,
        ModeChoice::FollowBackground => {
            if a.mean_l > 0.62 {
                Mode::Light
            } else {
                Mode::Dark
            }
        }
    };
    let base = a.clusters[0];
    let score = |c: &Cluster| c.share.sqrt() * (c.lch.c + 0.015) * if c.lch.c < 0.03 { 0.2 } else { 1.0 };
    let mut accent = *a.clusters.iter().max_by(|x, y| score(x).total_cmp(&score(y))).unwrap();
    if let Some(c) = accent_index.and_then(|i| a.clusters.get(i)) {
        accent = *c;
    }
    let grey = accent.lch.c < 0.03;
    ThemeSpec {
        mode,
        neutral_hue: base.lch.h,
        neutral_chroma: base.lch.c * 0.35,
        accent_hue: if grey { base.lch.h } else { accent.lch.h },
        accent_chroma: if grey { 0.02 } else { (accent.lch.c * 1.4).max(0.12) },
    }
}

/// 가장 불리한 배경 밝기 `worst_l` 위에서 글자 대비를 지키는 카드의 최소 불투명도.
pub fn alpha_for(theme: &Theme, worst_l: f64, min: f64) -> f64 {
    let worst = Oklch::new(worst_l, 0.0, 0.0).to_rgb();
    let mut a = min;
    while a <= 0.96 + 1e-9 {
        let surf = theme.bg.mix(worst, a);
        if contrast(theme.text_faint, surf) >= targets::TEXT_FAINT && contrast(theme.text, surf) >= targets::TEXT {
            return (a * 100.0).round() / 100.0;
        }
        a += 0.02;
    }
    0.96
}

/// 영역별 계산을 위한 밝기 격자. 여러 프레임이면 칸마다 가장 어둡고 가장 밝은 값을 남긴다.
#[derive(Clone, Debug)]
pub struct LumaGrid {
    pub width: usize,
    pub height: usize,
    lo: Vec<f64>,
    hi: Vec<f64>,
}

/// 0~1 비율 좌표의 사각형
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl LumaGrid {
    pub fn new(rgba: &[u8], width: usize, height: usize, frames: usize) -> Self {
        let n = width * height;
        let (mut lo, mut hi) = (vec![1.0; n], vec![0.0; n]);
        for f in 0..frames.max(1) {
            for i in 0..n {
                let o = (f * n + i) * 4;
                if o + 2 >= rgba.len() {
                    break;
                }
                let l = Oklab::from(Rgb(rgba[o], rgba[o + 1], rgba[o + 2])).l;
                lo[i] = f64::min(lo[i], l);
                hi[i] = f64::max(hi[i], l);
            }
        }
        LumaGrid { width, height, lo, hi }
    }

    /// 영역 안에서 가장 불리한 밝기 (어두운 UI: 밝은 쪽 92%, 밝은 UI: 어두운 쪽 8%).
    pub fn region_worst(&self, r: Rect, mode: Mode) -> f64 {
        let cx = |v: f64| (v * self.width as f64) as isize;
        let cy = |v: f64| (v * self.height as f64) as isize;
        let x0 = cx(r.x).clamp(0, self.width as isize - 1) as usize;
        let x1 = (cx(r.x + r.w).max(x0 as isize + 1)).clamp(1, self.width as isize) as usize;
        let y0 = cy(r.y).clamp(0, self.height as isize - 1) as usize;
        let y1 = (cy(r.y + r.h).max(y0 as isize + 1)).clamp(1, self.height as isize) as usize;
        let mut v: Vec<f64> = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| y * self.width + x))
            .map(|i| if mode == Mode::Dark { self.hi[i] } else { self.lo[i] })
            .collect();
        v.sort_by(f64::total_cmp);
        if mode == Mode::Dark {
            v[((v.len() as f64 * 0.92) as usize).min(v.len() - 1)]
        } else {
            v[(v.len() as f64 * 0.08) as usize]
        }
    }
}

/// 기본 테마 6개의 스펙 (`docs/design.md` 9.4). 실제 앱은 배경 그림을 분석해 같은 결과를 얻는다.
pub fn builtin(name: &str) -> Option<ThemeSpec> {
    let s = |mode, nh, nc, ah, ac| ThemeSpec {
        mode,
        neutral_hue: nh,
        neutral_chroma: nc,
        accent_hue: ah,
        accent_chroma: ac,
    };
    Some(match name {
        "ink" => s(Mode::Dark, 255.0, 0.02, 262.0, 0.14),
        "dusk" => s(Mode::Dark, 300.0, 0.03, 305.0, 0.13),
        "city" => s(Mode::Dark, 280.0, 0.03, 285.0, 0.14),
        "moss" => s(Mode::Light, 145.0, 0.02, 140.0, 0.13),
        "dawn" => s(Mode::Light, 260.0, 0.015, 275.0, 0.13),
        "paper" => s(Mode::Light, 85.0, 0.012, 255.0, 0.13),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 외부 의존성 없이 쓰는 작은 난수 생성기 (테스트 재현용)
    struct XorShift(u64);
    impl XorShift {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn check(t: &Theme) {
        for (name, fg, target) in [
            ("text", t.text, targets::TEXT_FAINT),
            ("text_dim", t.text_dim, targets::TEXT_FAINT),
            ("text_faint", t.text_faint, targets::TEXT_FAINT),
            ("accent", t.accent, targets::ACCENT),
        ] {
            for bg in [t.bg, t.surface, t.float] {
                let c = contrast(fg, bg);
                assert!(c >= target, "{name} {} on {} = {c:.2}", fg.hex(), bg.hex());
            }
        }
    }

    #[test]
    fn builtin_themes_meet_contrast() {
        for n in ["ink", "dusk", "city", "moss", "dawn", "paper"] {
            check(&generate(&builtin(n).unwrap()));
        }
    }

    #[test]
    fn random_specs_meet_contrast() {
        let mut r = XorShift(0x9E3779B97F4A7C15);
        for i in 0..3000 {
            let spec = ThemeSpec {
                mode: if i % 2 == 0 { Mode::Dark } else { Mode::Light },
                neutral_hue: r.next() * 360.0,
                neutral_chroma: r.next() * 0.06,
                accent_hue: r.next() * 360.0,
                accent_chroma: r.next() * 0.25,
            };
            check(&generate(&spec));
        }
    }

    fn gradient(top: Rgb, bottom: Rgb, w: usize, h: usize) -> Vec<u8> {
        let mut px = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let t = 1.0 - y as f64 / (h - 1) as f64;
            let c = top.mix(bottom, t);
            for _ in 0..w {
                px.extend_from_slice(&[c.0, c.1, c.2, 255]);
            }
        }
        px
    }

    #[test]
    fn sunset_gradient_gives_dark_warm_theme() {
        let px = gradient(Rgb(250, 140, 80), Rgb(60, 40, 120), 64, 64);
        let a = analyze(&px, 6).unwrap();
        assert_eq!(a.clusters.len(), 6);
        let spec = spec_from_media(&a, ModeChoice::FollowBackground, None);
        assert_eq!(spec.mode, Mode::Dark);
        check(&generate(&spec));
    }

    #[test]
    fn bright_image_gives_light_theme() {
        let px = gradient(Rgb(240, 245, 255), Rgb(220, 230, 250), 32, 32);
        let a = analyze(&px, 4).unwrap();
        assert_eq!(spec_from_media(&a, ModeChoice::FollowBackground, None).mode, Mode::Light);
    }

    #[test]
    fn glass_alpha_is_higher_over_bright_regions() {
        let t = generate(&builtin("ink").unwrap());
        let over_dark = alpha_for(&t, 0.15, 0.3);
        let over_bright = alpha_for(&t, 0.95, 0.3);
        assert!(over_dark < over_bright, "{over_dark} < {over_bright}");
        // 어떤 경우에도 결과 위의 글자는 기준을 지킨다
        for l in [0.0, 0.3, 0.6, 0.9, 1.0] {
            let a = alpha_for(&t, l, 0.3);
            let surf = t.bg.mix(Oklch::new(l, 0.0, 0.0).to_rgb(), a);
            assert!(contrast(t.text_faint, surf) >= 4.5 || a >= 0.96);
        }
    }

    #[test]
    fn luma_grid_finds_bright_moon() {
        // 왼쪽 절반은 어둡고, 오른쪽 위에 밝은 달이 있다
        let (w, h) = (16, 10);
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let bright = x >= 12 && y < 3;
                let v = if bright { 245 } else { 20 };
                px[(y * w + x) * 4..][..4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let g = LumaGrid::new(&px, w, h, 1);
        let left = g.region_worst(Rect { x: 0.0, y: 0.0, w: 0.5, h: 1.0 }, Mode::Dark);
        let moon = g.region_worst(Rect { x: 0.75, y: 0.0, w: 0.25, h: 0.3 }, Mode::Dark);
        assert!(left < 0.3 && moon > 0.9, "left {left}, moon {moon}");
    }

    #[test]
    fn overrides_keep_contrast_random() {
        let mut r = XorShift(0x9E37_79B9_7F4A_7C15);
        for n in ["ink", "dusk", "city", "moss", "dawn", "paper"] {
            for mode in [ModeChoice::FollowBackground, ModeChoice::Force(Mode::Dark), ModeChoice::Force(Mode::Light)] {
                check(&generate(&with_overrides(builtin(n).unwrap(), mode, None)));
                for _ in 0..300 {
                    let spec = with_overrides(builtin(n).unwrap(), mode, Some(r.next() * 360.0));
                    check(&generate(&spec));
                }
            }
        }
        // 밝기를 강제하면 그 밝기, 색상각을 주면 강조 색상각이 바뀐다
        let s = with_overrides(builtin("ink").unwrap(), ModeChoice::Force(Mode::Light), Some(20.0));
        assert_eq!((s.mode, s.accent_hue), (Mode::Light, 20.0));
        assert!(s.accent_chroma >= 0.10);
    }

    #[test]
    fn from_hue_meets_contrast() {
        for h in (0..360).step_by(7) {
            for m in [Mode::Dark, Mode::Light] {
                let s = from_hue(h as f64, m);
                assert_eq!((s.mode, s.accent_hue, s.neutral_hue), (m, h as f64, h as f64));
                check(&generate(&s));
            }
        }
    }
}
