//! 공간의 모양: 배경 그림 → 텍스처, 그림에 맞춘 색 (`docs/design.md` 8·9장)

use std::time::Instant;

use eve_theme::{Mode, ModeChoice, ThemeSpec, analyze, builtin, from_hue, generate, spec_from_media, with_overrides};
use eve_ui::wallpaper::{self, Image};
use eve_ui::{Backdrop, Palette};

/// 기본 배경을 그릴 크기. 화면을 꽉 채우게 늘려 그리므로 비율만 맞으면 된다
const WALL: (u32, u32) = (1920, 1200);
/// 사용자 그림은 이 폭보다 크면 줄인다 (GPU 메모리 절약)
const MAX_W: u32 = 2560;

/// 공간의 색을 정하는 값 (설정의 공간·테마 파일과 같은 뜻)
#[derive(Clone, Debug, PartialEq)]
pub struct Src {
    /// 기본 테마 이름 | "file"(그림) | "color"(내 색) | "glow"(색 빛무리)
    pub theme: String,
    pub file: Option<String>,
    pub mode: ModeChoice,
    pub accent: Option<f64>,
    pub hue: f64,
    pub spec: Option<ThemeSpec>,
    pub glow: Vec<(u8, u8, u8)>,
}

/// 배경과 색을 만든다. 돌려주는 `ThemeSpec`은 실제로 쓴 색 재료 (테마 내보내기에 쓴다)
pub fn build(ctx: &egui::Context, src: &Src, blur: f32) -> Result<(Palette, Backdrop, ThemeSpec), String> {
    let t0 = Instant::now();
    let forced = |m: Mode| match src.mode {
        ModeChoice::Force(f) => f,
        ModeChoice::FollowBackground => m,
    };
    let (img, spec) = match (src.theme.as_str(), src.file.as_deref()) {
        ("file", Some(path)) => {
            let img = load_image(path)?;
            let a = analyze(&img.rgba, 6).ok_or("그림에서 색을 찾지 못했습니다")?;
            let spec = spec_from_media(&a, src.mode, None);
            (img, spec)
        }
        ("color", _) => {
            let mode = forced(Mode::Dark);
            let spec = from_hue(src.hue, mode);
            let c = eve_theme::Oklch::new(0.68, 0.15, spec.accent_hue).to_rgb();
            (wallpaper::from_color((c.0, c.1, c.2), mode == Mode::Dark, WALL.0, WALL.1), spec)
        }
        ("glow", _) => {
            let base = src.spec.unwrap_or_else(|| builtin("ink").expect("기본 테마"));
            let spec = with_overrides(base, src.mode, None);
            (wallpaper::from_colors(&src.glow, spec.mode == Mode::Dark, WALL.0, WALL.1), spec)
        }
        (name, _) => {
            let name = if builtin(name).is_some() { name } else { "ink" };
            let spec = with_overrides(builtin(name).expect("기본 테마"), src.mode, None);
            (wallpaper::render(name, WALL.0, WALL.1), spec)
        }
    };
    let spec = with_overrides(spec, ModeChoice::FollowBackground, src.accent);
    let theme = generate(&spec);
    let palette = Palette::from_theme(&theme);
    let bd = Backdrop::new(ctx, &img, theme, blur);
    eprintln!("배경 준비: {:?} ({}×{})", t0.elapsed(), img.width, img.height);
    Ok((palette, bd, spec))
}

fn load_image(path: &str) -> Result<Image, String> {
    let img = image::open(path).map_err(|e| format!("그림을 열 수 없습니다 ({path}): {e}"))?;
    let img = if img.width() > MAX_W { img.thumbnail(MAX_W, u32::MAX) } else { img };
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return Err("빈 그림입니다".into());
    }
    // 투명한 부분은 검정 위에 얹는다 (배경은 불투명해야 한다)
    let mut px = rgba.into_raw();
    for p in px.as_chunks_mut::<4>().0.iter_mut() {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = (*c as u32 * a / 255) as u8;
        }
        p[3] = 255;
    }
    Ok(Image { width, height, rgba: px })
}

/// AI 테마를 미리 볼 모양: 지금 모양에서 색만 AI 것으로 ("glow" 배경, 강조색·밝기는 AI 것 그대로)
pub fn ai_preview(cur: &Src, idea: &eve_ai::theme::ThemeIdea) -> Src {
    Src {
        theme: "glow".into(),
        file: None,
        mode: ModeChoice::FollowBackground,
        accent: None,
        hue: cur.hue,
        spec: Some(idea.spec),
        glow: idea.glow.clone(),
    }
}

/// AI 테마 미리보기를 `at` 공간에서 시작할 때 원래 모양(`cur`)을 맡긴다.
/// 같은 공간을 다시 만들면 처음 원래 모양을 지킨다. 다른 공간의 미리보기가 남아 있으면 그 공간과
/// 되돌릴 모양을 돌려준다 (적용하지 않은 미리보기가 그대로 저장되지 않게)
pub fn hold_original(backup: &mut Option<(usize, Src)>, at: usize, cur: &Src) -> Option<(usize, Src)> {
    match backup {
        Some((i, _)) if *i == at => None,
        _ => backup.replace((at, cur.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eve_ai::theme::ThemeIdea;

    fn src(theme: &str) -> Src {
        Src {
            theme: theme.into(),
            file: None,
            mode: ModeChoice::FollowBackground,
            accent: None,
            hue: 262.0,
            spec: None,
            glow: vec![],
        }
    }

    #[test]
    fn hold_original_keeps_first_and_returns_other_space() {
        let mut b = None;
        assert_eq!(hold_original(&mut b, 0, &src("ink")), None);
        // 같은 공간에서 다시 만들면 처음 원래 모양 그대로
        assert_eq!(hold_original(&mut b, 0, &src("glow")), None);
        assert_eq!(b, Some((0, src("ink"))));
        // 다른 공간에서 만들면 앞 공간은 되돌릴 것으로 돌려준다
        assert_eq!(hold_original(&mut b, 1, &src("moss")), Some((0, src("ink"))));
        assert_eq!(b, Some((1, src("moss"))));
    }

    #[test]
    fn ai_preview_uses_glow_and_ai_colors() {
        let cur = Src {
            theme: "file".into(),
            file: Some("/사진/a.jpg".into()),
            mode: ModeChoice::Force(Mode::Dark),
            accent: Some(30.0),
            hue: 100.0,
            spec: None,
            glow: vec![],
        };
        let idea = ThemeIdea::from_tool_input(&eve_ai::json!({
            "name": "벚꽃", "mode": "light", "neutral_hue": 350.0, "neutral_chroma": 0.02,
            "accent_hue": 355.0, "accent_chroma": 0.12, "glow": ["#F4B6C2"]
        }))
        .unwrap();
        let p = ai_preview(&cur, &idea);
        assert_eq!(p.theme, "glow");
        assert_eq!(p.file, None);
        assert_eq!(p.mode, ModeChoice::FollowBackground, "AI가 고른 밝기를 쓴다");
        assert_eq!(p.accent, None, "AI가 고른 강조색을 쓴다");
        assert_eq!(p.spec, Some(idea.spec));
        assert_eq!(p.glow, idea.glow);
        assert_eq!(p.hue, cur.hue, "내 색 값은 그대로 둔다");
    }
}
