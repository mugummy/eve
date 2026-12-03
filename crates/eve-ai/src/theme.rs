//! 말로 만드는 테마 ("벚꽃 느낌으로").
//!
//! 모델에게 [`theme_tool`] 하나를 주고 분위기를 말로 설명하면, 바탕·강조색의 색상각과 채도,
//! 배경 빛무리 색 1~4개를 받는다. 글자 대비는 `eve-theme`가 맞추므로 모델은 색의 느낌에만 집중한다.
//! 받은 값은 믿지 않는다: 범위를 벗어나면 잘라 쓰고, 잘못된 색은 버린다.

use eve_theme::{Mode, ThemeSpec};
use serde_json::{Value, json};

use crate::{Message, Tool};

/// 이름 최대 글자 수
const MAX_NAME: usize = 40;
/// 빛무리 색 최대 개수
const MAX_GLOW: usize = 4;
/// 채도 최대값 (OKLCH)
const MAX_CHROMA: f64 = 0.4;

pub const SYSTEM: &str = "\
너는 Eve 웹 브라우저의 테마를 만든다. 사용자가 분위기를 말로 설명하면 make_theme 도구를 정확히 한 번 부른다.

- 바탕(neutral)은 차분하게: 채도 0.01~0.04 정도의 옅은 색. 강조색(accent)은 분위기를 가장 잘 나타내는 색으로 채도 0.08~0.18.
- 색상각은 OKLCH 기준 0~360도 (빨강 약 25, 주황 60, 노랑 95, 초록 145, 청록 195, 파랑 255, 보라 300, 분홍 350).
- mode: 밤·바다 깊은 곳처럼 어두운 느낌이면 \"dark\", 아침·종이·꽃처럼 밝은 느낌이면 \"light\".
- glow: 배경 그림에 은은하게 번질 색 1~4개를 \"#RRGGBB\"로.
- name: 짧은 한국어 이름 (예: \"벚꽃\", \"한밤 바다\").
- 글자 대비는 Eve가 자동으로 맞추니 읽기 쉬움은 걱정하지 말고 색 이름과 느낌에 집중한다.";

pub fn theme_tool() -> Tool {
    let num = |d: &str| json!({ "type": "number", "description": d });
    Tool {
        name: "make_theme".into(),
        description: "Eve에 적용할 테마를 저장한다 (사용자가 미리 보고 적용한다).".into(),
        schema: json!({
            "type": "object",
            "properties": {
                "name": { "type": "string", "description": "짧은 한국어 이름" },
                "mode": { "type": "string", "enum": ["dark", "light"] },
                "neutral_hue": num("바탕 색상각 (OKLCH, 0~360)"),
                "neutral_chroma": num("바탕 채도 (0.01~0.04 권장)"),
                "accent_hue": num("강조색 색상각 (OKLCH, 0~360)"),
                "accent_chroma": num("강조색 채도 (0.08~0.18 권장)"),
                "glow": {
                    "type": "array",
                    "items": { "type": "string", "description": "#RRGGBB" },
                    "minItems": 1,
                    "maxItems": MAX_GLOW
                }
            },
            "required": ["name", "mode", "neutral_hue", "neutral_chroma", "accent_hue", "accent_chroma", "glow"],
            "additionalProperties": false
        }),
    }
}

/// AI가 만든 테마
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeIdea {
    /// 40자 이하
    pub name: String,
    pub mode: Mode,
    pub spec: ThemeSpec,
    /// 배경 빛무리 색 (1~4개)
    pub glow: Vec<(u8, u8, u8)>,
}

/// "#RRGGBB" → 색 (다른 모양은 None)
fn parse_hex(s: &str) -> Option<(u8, u8, u8)> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some((b(0)?, b(2)?, b(4)?))
}

impl ThemeIdea {
    /// `make_theme` 도구 입력으로 만든다. 범위를 벗어난 값은 잘라 쓰고, 잘못된 색은 버린다
    pub fn from_tool_input(v: &Value) -> Result<ThemeIdea, String> {
        if v.get("__invalid_json").is_some() || !v.is_object() {
            return Err("테마 내용이 올바른 JSON이 아닙니다".into());
        }
        let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite());
        let hue = |x: f64| x.rem_euclid(360.0);
        let chroma = |x: f64| x.clamp(0.0, MAX_CHROMA);
        let name = v.get("name").and_then(Value::as_str).map(str::trim).unwrap_or("");
        let name = if name.is_empty() { "AI 테마".to_string() } else { name.chars().take(MAX_NAME).collect() };
        let mode = match v.get("mode").and_then(Value::as_str) {
            Some("light") => Mode::Light,
            _ => Mode::Dark,
        };
        let accent_hue = hue(num("accent_hue").unwrap_or(262.0));
        let spec = ThemeSpec {
            mode,
            neutral_hue: hue(num("neutral_hue").unwrap_or(accent_hue)),
            neutral_chroma: chroma(num("neutral_chroma").unwrap_or(0.02)),
            accent_hue,
            accent_chroma: chroma(num("accent_chroma").unwrap_or(0.12)),
        };
        let mut glow: Vec<(u8, u8, u8)> = v
            .get("glow")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).filter_map(parse_hex).take(MAX_GLOW).collect())
            .unwrap_or_default();
        if glow.is_empty() {
            let c = eve_theme::Oklch::new(0.68, spec.accent_chroma.max(0.10), spec.accent_hue).to_rgb();
            glow.push((c.0, c.1, c.2));
        }
        Ok(ThemeIdea { name, mode, spec, glow })
    }

    /// 모델의 답에서 `make_theme` 호출을 찾아 읽는다
    pub fn from_message(m: &Message) -> Result<ThemeIdea, String> {
        match m.tool_uses().find(|(_, n, _)| *n == "make_theme") {
            Some((_, _, input)) => ThemeIdea::from_tool_input(input),
            None => Err("AI가 테마를 만들지 않았습니다. 설명을 바꿔 다시 해 보세요".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Role};

    #[test]
    fn idea_reads_valid_input() {
        let v = json!({
            "name": "벚꽃",
            "mode": "light",
            "neutral_hue": 350.0,
            "neutral_chroma": 0.02,
            "accent_hue": 355.0,
            "accent_chroma": 0.12,
            "glow": ["#F4B6C2", "#ffe4ec"]
        });
        let i = ThemeIdea::from_tool_input(&v).unwrap();
        assert_eq!(i.name, "벚꽃");
        assert_eq!(i.mode, Mode::Light);
        assert_eq!(i.spec.mode, Mode::Light);
        assert_eq!(
            (i.spec.neutral_hue, i.spec.neutral_chroma, i.spec.accent_hue, i.spec.accent_chroma),
            (350.0, 0.02, 355.0, 0.12)
        );
        assert_eq!(i.glow, [(0xF4, 0xB6, 0xC2), (0xFF, 0xE4, 0xEC)]);
    }

    #[test]
    fn idea_clamps_wild_values() {
        // 계획의 검토 초점 3: 색상각 999, 채도 -1, 색 20개, 이름 1,000자
        let v = json!({
            "name": "가".repeat(1000),
            "mode": "purple",
            "neutral_hue": 999.0,
            "neutral_chroma": -1.0,
            "accent_hue": -30.0,
            "accent_chroma": 9.0,
            "glow": (0..20).map(|i| format!("#{:02x}2233", i * 10)).collect::<Vec<_>>()
        });
        let i = ThemeIdea::from_tool_input(&v).unwrap();
        assert_eq!(i.name.chars().count(), 40);
        assert_eq!(i.mode, Mode::Dark, "모르는 밝기는 어둡게");
        assert!((i.spec.neutral_hue - 279.0).abs() < 1e-9, "{}", i.spec.neutral_hue);
        assert_eq!(i.spec.neutral_chroma, 0.0);
        assert!((i.spec.accent_hue - 330.0).abs() < 1e-9);
        assert_eq!(i.spec.accent_chroma, 0.4);
        assert_eq!(i.glow.len(), 4);
        // 잘못된 색은 버리고, 하나도 없으면 강조색으로 하나
        let v = json!({ "name": " ", "mode": "dark", "neutral_hue": "x", "accent_hue": 200.0, "accent_chroma": 0.1,
                        "glow": ["red", "#12345", 7, "#GGGGGG"] });
        let i = ThemeIdea::from_tool_input(&v).unwrap();
        assert_eq!(i.name, "AI 테마");
        assert_eq!(i.glow.len(), 1);
        assert!(i.spec.neutral_hue.is_finite() && i.spec.neutral_chroma.is_finite());
        // 숫자가 아닌 무한대·NaN 같은 값도 멈추지 않는다
        assert!(ThemeIdea::from_tool_input(&json!({"__invalid_json": "{"})).is_err());
        assert!(ThemeIdea::from_tool_input(&json!("문자열")).is_err());
    }

    #[test]
    fn idea_without_tool_is_error() {
        let m = Message { role: Role::Assistant, blocks: vec![Block::Text("좋아요!".into())], raw: None };
        assert!(ThemeIdea::from_message(&m).is_err());
        let m = Message {
            role: Role::Assistant,
            blocks: vec![Block::ToolUse {
                id: "1".into(),
                name: "make_theme".into(),
                input: json!({"name": "바다", "mode": "dark", "accent_hue": 220.0, "accent_chroma": 0.12}),
            }],
            raw: None,
        };
        assert_eq!(ThemeIdea::from_message(&m).unwrap().name, "바다");
    }

    #[test]
    fn tool_schema_names_required_fields() {
        let t = theme_tool();
        assert_eq!(t.name, "make_theme");
        let req: Vec<&str> = t.schema["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        for k in ["name", "mode", "neutral_hue", "neutral_chroma", "accent_hue", "accent_chroma", "glow"] {
            assert!(req.contains(&k), "{k}");
            assert!(t.schema["properties"].get(k).is_some(), "{k}");
        }
        assert!(!SYSTEM.is_empty());
    }
}
