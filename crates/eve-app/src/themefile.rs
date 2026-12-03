//! 테마 파일 (`.evetheme`): 공간의 색과 전체 디자인 값을 사람이 읽을 수 있는 TOML 부분 집합으로 (`docs/design.md` 8.6).
//!
//! 공개된 값만 담으므로 업데이트로 화면 구조가 바뀌어도 그대로 읽힌다. 모르는 키·잘못된 값은 건너뛰고 기본값을 쓴다.
//! 그림 파일 경로는 담지 않는다 (다른 컴퓨터에서는 무의미하고 개인 경로가 드러난다) — 그림 배경은 뽑은 색으로 바꿔 담는다.

use eve_theme::{Mode, ModeChoice, Oklch, ThemeSpec, builtin};
use eve_ui::tokens::{Corners, Motion, Style, TextSize};

/// 파일 전체에서 읽는 최대 크기와 한 줄의 최대 길이 (손으로 고친 이상한 파일에도 멈추지 않게)
const MAX_FILE: usize = 64 * 1024;
const MAX_LINE: usize = 4096;
const MAX_NAME: usize = 40;
const MAX_GLOW: usize = 4;

/// 테마 파일 하나: 공간의 색 + 전체 디자인 값
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeFile {
    pub name: String,
    /// 기본 테마 이름 | "color"(내 색) | "glow"(색 빛무리)
    pub theme: String,
    pub mode: ModeChoice,
    /// 강조 색상각을 바꿈 (없으면 테마 색 그대로)
    pub accent: Option<f64>,
    /// "내 색"의 색상각
    pub hue: f64,
    /// "glow" 테마의 색 재료 (없으면 기본 "먹")
    pub spec: Option<ThemeSpec>,
    /// "glow" 테마의 배경 빛무리 색 (넷까지)
    pub glow: Vec<(u8, u8, u8)>,
    pub style: Style,
}

impl Default for ThemeFile {
    fn default() -> Self {
        ThemeFile {
            name: "내 테마".into(),
            theme: "ink".into(),
            mode: ModeChoice::FollowBackground,
            accent: None,
            hue: 262.0,
            spec: None,
            glow: Vec::new(),
            style: Style::default(),
        }
    }
}

/// 테마 이름이 아는 것인가 (아니면 기본 "먹")
pub fn known_theme(name: &str) -> bool {
    builtin(name).is_some() || name == "color" || name == "glow"
}

pub fn mode_key(m: ModeChoice) -> &'static str {
    match m {
        ModeChoice::FollowBackground => "auto",
        ModeChoice::Force(Mode::Dark) => "dark",
        ModeChoice::Force(Mode::Light) => "light",
    }
}

pub fn parse_mode(v: &str) -> Option<ModeChoice> {
    Some(match v {
        "auto" => ModeChoice::FollowBackground,
        "dark" => ModeChoice::Force(Mode::Dark),
        "light" => ModeChoice::Force(Mode::Light),
        _ => return None,
    })
}

/// 색상각 (0~360으로 접는다). 숫자가 아니면 None
pub fn parse_hue(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().filter(|h| h.is_finite()).map(|h| h.rem_euclid(360.0))
}

pub fn hex(c: (u8, u8, u8)) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

pub fn parse_hex(v: &str) -> Option<(u8, u8, u8)> {
    let h = v.trim().strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let n = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some((n(0)?, n(2)?, n(4)?))
}

/// 색 목록 "#aabbcc,#ddeeff" (넷까지, 잘못된 것은 버림)
pub fn parse_glow(items: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<(u8, u8, u8)> {
    items.into_iter().filter_map(|x| parse_hex(x.as_ref())).take(MAX_GLOW).collect()
}

/// 테마 스펙 "dark,nh,nc,ah,ac"
pub fn spec_line(s: &ThemeSpec) -> String {
    let m = if s.mode == Mode::Dark { "dark" } else { "light" };
    format!("{m},{},{},{},{}", s.neutral_hue, s.neutral_chroma, s.accent_hue, s.accent_chroma)
}

pub fn parse_spec(v: &str) -> Option<ThemeSpec> {
    let f: Vec<&str> = v.split(',').map(str::trim).collect();
    let [m, nh, nc, ah, ac] = f[..] else { return None };
    let mode = match m {
        "dark" => Mode::Dark,
        "light" => Mode::Light,
        _ => return None,
    };
    let num = |x: &str| x.parse::<f64>().ok().filter(|v| v.is_finite());
    Some(ThemeSpec {
        mode,
        neutral_hue: num(nh)?.rem_euclid(360.0),
        neutral_chroma: num(nc)?.clamp(0.0, 0.4),
        accent_hue: num(ah)?.rem_euclid(360.0),
        accent_chroma: num(ac)?.clamp(0.0, 0.4),
    })
}

/// 디자인 값 → (키, 값) 줄 (설정 파일과 테마 파일이 같이 쓴다)
pub fn style_pairs(s: &Style) -> Vec<(&'static str, String)> {
    let corners = match s.corners {
        Corners::Sharp => "sharp",
        Corners::Normal => "normal",
        Corners::Round => "round",
    };
    let text = match s.text {
        TextSize::Small => "small",
        TextSize::Normal => "normal",
        TextSize::Large => "large",
    };
    let motion = match s.motion {
        Motion::Off => "off",
        Motion::Fast => "fast",
        Motion::Normal => "normal",
        Motion::Slow => "slow",
    };
    vec![
        ("corners", corners.into()),
        ("text", text.into()),
        ("motion", motion.into()),
        ("blur", s.blur.to_string()),
        ("opacity", s.opacity.to_string()),
        ("edge_light", s.edge_light.to_string()),
    ]
}

/// 디자인 값 한 줄을 읽는다. 아는 키면 true (값이 이상하면 바꾸지 않는다)
pub fn apply_style(s: &mut Style, k: &str, v: &str) -> bool {
    let v = v.trim();
    let num = |v: &str, lo: i64, hi: i64| v.parse::<i64>().ok().map(|n| n.clamp(lo, hi) as u8);
    match k {
        "corners" => {
            s.corners = match v {
                "sharp" => Corners::Sharp,
                "round" => Corners::Round,
                "normal" => Corners::Normal,
                _ => s.corners,
            }
        }
        "text" => {
            s.text = match v {
                "small" => TextSize::Small,
                "large" => TextSize::Large,
                "normal" => TextSize::Normal,
                _ => s.text,
            }
        }
        "motion" => {
            s.motion = match v {
                "off" => Motion::Off,
                "fast" => Motion::Fast,
                "slow" => Motion::Slow,
                "normal" => Motion::Normal,
                _ => s.motion,
            }
        }
        "glass" => s.glass = matches!(v, "true" | "1" | "on"),
        "blur" => s.blur = num(v, 8, 40).unwrap_or(s.blur),
        "opacity" => s.opacity = num(v, 0, 40).unwrap_or(s.opacity),
        "edge_light" => s.edge_light = matches!(v, "true" | "1" | "on"),
        _ => return false,
    }
    true
}

/// TOML 문자열 (따옴표·역슬래시·줄바꿈을 막는다)
fn quote(v: &str) -> String {
    let mut o = String::from("\"");
    for ch in v.chars() {
        match ch {
            '"' => o += "\\\"",
            '\\' => o += "\\\\",
            '\n' | '\r' | '\t' => o.push(' '),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// 값 하나: "문자열"이면 풀고, 아니면 그대로
fn unquote(v: &str) -> String {
    let v = v.trim();
    let Some(inner) = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')) else { return v.to_string() };
    let mut o = String::new();
    let mut esc = false;
    for ch in inner.chars() {
        if esc {
            o.push(ch);
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else {
            o.push(ch);
        }
    }
    o
}

/// 배열 `["a", "b", 3]` → 각 값
fn items(v: &str) -> Vec<String> {
    let v = v.trim();
    let Some(inner) = v.strip_prefix('[').and_then(|x| x.strip_suffix(']')) else { return Vec::new() };
    inner.split(',').map(unquote).filter(|x| !x.is_empty()).collect()
}

fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

impl ThemeFile {
    pub fn to_text(&self) -> String {
        let mut o = String::from("# Eve 테마 — 공개된 디자인 값만 담는다. 손으로 고쳐도 된다\n");
        o += &format!(
            "name = {}\ntheme = {}\nmode = {}\nhue = {}\n",
            quote(&self.name),
            quote(&self.theme),
            quote(mode_key(self.mode)),
            self.hue
        );
        if let Some(a) = self.accent {
            o += &format!("accent = {a}\n");
        }
        if let Some(sp) = &self.spec {
            o += &format!("spec = {}\n", quote(&spec_line(sp)));
        }
        if !self.glow.is_empty() {
            let list: Vec<String> = self.glow.iter().map(|c| quote(&hex(*c))).collect();
            o += &format!("glow = [{}]\n", list.join(", "));
        }
        o += &format!("glass = {}\n", self.style.glass);
        for (k, v) in style_pairs(&self.style) {
            let v = if v.parse::<f64>().is_ok() || v == "true" || v == "false" { v } else { quote(&v) };
            o += &format!("{k} = {v}\n");
        }
        o
    }

    /// 모르는 키·잘못된 값은 건너뛴다 (그 값은 기본값)
    pub fn from_text(text: &str) -> ThemeFile {
        let mut t = ThemeFile::default();
        for line in cut(text, MAX_FILE).lines() {
            let line = line.trim();
            if line.len() > MAX_LINE || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "name" => {
                    let n: String = unquote(v).chars().take(MAX_NAME).collect();
                    if !n.trim().is_empty() {
                        t.name = n;
                    }
                }
                "theme" => {
                    let n = unquote(v);
                    if known_theme(&n) {
                        t.theme = n;
                    }
                }
                "mode" => t.mode = parse_mode(&unquote(v)).unwrap_or(t.mode),
                "hue" => t.hue = parse_hue(v).unwrap_or(t.hue),
                "accent" => t.accent = parse_hue(v).or(t.accent),
                "spec" => t.spec = parse_spec(&unquote(v)).or(t.spec),
                "glow" => t.glow = parse_glow(items(v)),
                k => {
                    apply_style(&mut t.style, k, &unquote(v));
                }
            }
        }
        t
    }

    /// 공간의 모양에서 만든다. 그림 배경(`file`)은 그림에서 뽑은 색 재료(`picked`)로 바꿔 경로 없이 담는다
    pub fn from_src(name: &str, src: &crate::look::Src, style: &Style, picked: Option<ThemeSpec>) -> ThemeFile {
        let mut t = ThemeFile {
            name: name.chars().take(MAX_NAME).collect(),
            theme: src.theme.clone(),
            mode: src.mode,
            accent: src.accent,
            hue: src.hue,
            spec: src.spec,
            glow: src.glow.clone(),
            style: *style,
        };
        if !known_theme(&t.theme) {
            t.theme = "glow".into();
            t.spec = picked;
            t.glow = picked.map(|s| glow_of(&s)).unwrap_or_default();
        }
        t
    }

    /// 화면에 쓸 모양 (그림 경로 없음, 모르는 테마는 기본)
    pub fn to_src(&self) -> crate::look::Src {
        crate::look::Src {
            theme: if known_theme(&self.theme) { self.theme.clone() } else { "ink".into() },
            file: None,
            mode: self.mode,
            accent: self.accent,
            hue: self.hue,
            spec: self.spec,
            glow: self.glow.clone(),
        }
    }
}

/// 테마 재료에서 배경 빛무리 색 둘 (강조색, 바탕 색 계열)
pub fn glow_of(s: &ThemeSpec) -> Vec<(u8, u8, u8)> {
    let a = Oklch::new(0.70, s.accent_chroma.max(0.08), s.accent_hue).to_rgb();
    let n = Oklch::new(0.55, (s.neutral_chroma * 3.0).max(0.04), s.neutral_hue).to_rgb();
    vec![(a.0, a.1, a.2), (n.0, n.1, n.2)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn src_round_trip_drops_picture_path() {
        let src = crate::look::Src {
            theme: "file".into(),
            file: Some("/pics/사진.jpg".into()),
            mode: ModeChoice::Force(eve_theme::Mode::Light),
            accent: Some(20.0),
            hue: 140.0,
            spec: None,
            glow: vec![],
        };
        let picked = eve_theme::builtin("dawn");
        let t = ThemeFile::from_src("업무", &src, &Style::default(), picked);
        assert_eq!(t.theme, "glow");
        assert!(!t.to_text().contains("사진"));
        let back = t.to_src();
        assert_eq!((back.theme.as_str(), back.file.clone(), back.mode), ("glow", None, src.mode));
        assert_eq!((back.accent, back.hue, back.spec), (Some(20.0), 140.0, picked));
        // 모르는 테마 이름은 기본으로
        let t = ThemeFile { theme: "../../x".into(), ..ThemeFile::default() };
        assert_eq!(t.to_src().theme, "ink");
    }
    use eve_theme::{Mode, ModeChoice, ThemeSpec};
    use eve_ui::tokens::{Corners, Motion, Style, TextSize};

    fn sample() -> ThemeFile {
        ThemeFile {
            name: "벚꽃 \"봄\"".into(),
            theme: "glow".into(),
            mode: ModeChoice::Force(Mode::Light),
            accent: Some(340.5),
            hue: 120.0,
            spec: Some(ThemeSpec {
                mode: Mode::Light,
                neutral_hue: 350.0,
                neutral_chroma: 0.02,
                accent_hue: 340.0,
                accent_chroma: 0.15,
            }),
            glow: vec![(255, 192, 203), (170, 85, 119)],
            style: Style {
                corners: Corners::Round,
                text: TextSize::Large,
                motion: Motion::Off,
                glass: false,
                blur: 32,
                opacity: 12,
                edge_light: false,
            },
        }
    }

    #[test]
    fn theme_file_round_trips() {
        let t = sample();
        let text = t.to_text();
        assert!(text.starts_with("# Eve 테마"));
        assert_eq!(ThemeFile::from_text(&text), t);
        // 기본값도
        assert_eq!(ThemeFile::from_text(&ThemeFile::default().to_text()), ThemeFile::default());
    }

    #[test]
    fn theme_file_reads_garbage_safely() {
        let long = "x".repeat(100_000);
        let text = format!(
            "mode = \"dark\"\nfuture = 1\nblur = \"x\"\naccent = 999\nopacity = -5\ncorners = \"wavy\"\nglow = [\"#zzzzzz\", \"#ff0000\", 7]\n{long} = 1\nname = \"{long}\"\n= \n"
        );
        let t = ThemeFile::from_text(&text);
        assert_eq!(t.style.blur, Style::default().blur, "숫자가 아니면 기본값");
        assert_eq!(t.accent, Some(279.0), "색상각은 360의 나머지");
        assert_eq!(t.style.opacity, 0);
        assert_eq!(t.style.corners, Corners::Normal);
        assert_eq!(t.glow, vec![(255, 0, 0)]);
        assert_eq!(t.mode, ModeChoice::Force(Mode::Dark));
        assert!(t.name.chars().count() <= 40);
        assert_eq!(ThemeFile::from_text(""), ThemeFile::default());
        // 아주 큰 파일도 앞부분만 읽고 멈추지 않는다
        let huge = format!("name = \"a\"\n{}", "# 주석\n".repeat(200_000));
        assert_eq!(ThemeFile::from_text(&huge).name, "a");
    }

    #[test]
    fn theme_file_has_no_paths() {
        let sp = crate::look::Src {
            theme: "file".into(),
            file: Some("/pics/Pictures/me.jpg".into()),
            mode: ModeChoice::FollowBackground,
            accent: None,
            hue: 262.0,
            spec: None,
            glow: vec![],
        };
        let picked = ThemeSpec {
            mode: Mode::Dark,
            neutral_hue: 200.0,
            neutral_chroma: 0.03,
            accent_hue: 30.0,
            accent_chroma: 0.14,
        };
        let t = ThemeFile::from_src("일 \\ 개인/집", &sp, &Style::default(), Some(picked));
        assert_eq!(t.theme, "glow");
        assert_eq!(t.spec, Some(picked));
        assert!(!t.glow.is_empty());
        let text = t.to_text();
        assert!(!text.contains("Pictures") && !text.contains("me.jpg"), "{text}");
        // 공간 이름의 / \ 도 이름 줄에만 (경로 줄은 없다)
        assert!(!text.lines().any(|l| l.starts_with("file")), "{text}");
        // 공간으로 되돌리면 그림 없이 빛무리 테마
        let back = t.to_src();
        assert_eq!((back.theme.as_str(), back.file.as_deref()), ("glow", None));
        assert_eq!(back.glow, t.glow);
    }
}
