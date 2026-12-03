//! "이 사이트 깔끔하게": 페이지 구조 요약을 보고 숨길 요소의 선택자를 고른다 (사이트 부스트).
//!
//! 모델에게 [`clean_tool`] 하나를 주고 페이지 구조 요약(태그·id·class·역할·크기·짧은 글)을 보내면,
//! 숨길 요소의 CSS 선택자와 한 줄 설명을 받는다. 선택자는 믿지 않는다: 부르는 쪽의 검사를 통과한 것만 쓴다.

use serde_json::{Value, json};

use crate::{Message, Tool};

/// 한 번에 숨길 선택자 최대 수
pub const MAX_HIDE: usize = 30;
/// 설명 최대 글자 수
pub const MAX_SUMMARY: usize = 120;

pub const SYSTEM: &str = "\
너는 Eve 웹 브라우저에서 사이트를 깔끔하게 정리한다. 사용자가 보는 페이지의 구조 요약을 받으면 clean_site 도구를 정확히 한 번 부른다.

- 요약의 각 줄은 `선택자 | 역할 | 너비x높이 | 짧은 글` 모양이다. 들여쓰기는 깊이다.
- 숨길 것: 광고, 배너, 팝업·오버레이, 쿠키·뉴스레터·앱 설치 권유, 추천·인기 글 상자, 댓글 아닌 곁가지 위젯, 떠 있는 공유 버튼.
- 숨기지 말 것: 본문(기사·글·영상·검색 결과), 사이트를 쓰는 데 필요한 메뉴·검색·로그인, 댓글.
- hide에는 요약에 나온 선택자를 그대로 쓴다. 확실한 것만, 많아야 30개.
- summary: 무엇을 숨겼는지 짧은 한국어 한 문장 (예: \"광고 3곳과 뉴스레터 팝업을 숨깁니다\").
- 숨길 것이 없으면 hide를 빈 배열로 두고 summary에 그렇게 쓴다.";

pub fn clean_tool() -> Tool {
    Tool {
        name: "clean_site".into(),
        description: "페이지에서 숨길 요소의 선택자를 정한다 (사용자가 미리 보고 적용한다).".into(),
        schema: json!({
            "type": "object",
            "properties": {
                "hide": {
                    "type": "array",
                    "items": { "type": "string", "description": "요약에 나온 CSS 선택자" },
                    "maxItems": MAX_HIDE
                },
                "summary": { "type": "string", "description": "무엇을 숨기는지 짧은 한국어 한 문장" }
            },
            "required": ["hide", "summary"],
            "additionalProperties": false
        }),
    }
}

/// AI가 고른 정리
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanIdea {
    /// 검사를 통과한 선택자 (중복 없이, 최대 [`MAX_HIDE`]개)
    pub hide: Vec<String>,
    /// 한 줄 설명
    pub summary: String,
}

impl CleanIdea {
    /// `clean_site` 도구 입력으로 만든다. `valid`를 통과한 선택자만 남기고, 하나도 없으면 오류
    pub fn from_tool_input(v: &Value, valid: &dyn Fn(&str) -> bool) -> Result<CleanIdea, String> {
        if v.get("__invalid_json").is_some() || !v.is_object() {
            return Err("AI의 답이 올바른 JSON이 아닙니다".into());
        }
        let mut hide: Vec<String> = Vec::new();
        for s in v.get("hide").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let s = s.trim();
            if hide.len() < MAX_HIDE && !s.is_empty() && valid(s) && !hide.iter().any(|h| h == s) {
                hide.push(s.to_string());
            }
        }
        let summary: String =
            v.get("summary").and_then(Value::as_str).map(str::trim).unwrap_or("").chars().take(MAX_SUMMARY).collect();
        if hide.is_empty() {
            return Err(if summary.is_empty() { "AI가 숨길 것을 찾지 못했습니다".into() } else { summary });
        }
        let summary = if summary.is_empty() { format!("요소 {}개를 숨깁니다", hide.len()) } else { summary };
        Ok(CleanIdea { hide, summary })
    }

    /// 모델의 답에서 `clean_site` 호출을 찾아 읽는다
    pub fn from_message(m: &Message, valid: &dyn Fn(&str) -> bool) -> Result<CleanIdea, String> {
        match m.tool_uses().find(|(_, n, _)| *n == "clean_site") {
            Some((_, _, input)) => CleanIdea::from_tool_input(input, valid),
            None => Err("AI가 정리할 것을 고르지 않았습니다. 다시 해 보세요".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Message, Role};
    use serde_json::json;

    fn ok(s: &str) -> bool {
        !s.contains('{') && s != "body"
    }

    #[test]
    fn idea_keeps_only_valid_selectors() {
        let v = json!({ "hide": ["#ad", " .banner ", "body", "a{b}", "#ad", ""], "summary": "광고 2곳을 숨깁니다" });
        let i = CleanIdea::from_tool_input(&v, &ok).unwrap();
        assert_eq!(i.hide, vec!["#ad".to_string(), ".banner".to_string()]);
        assert_eq!(i.summary, "광고 2곳을 숨깁니다");
    }

    #[test]
    fn idea_caps_count_and_summary() {
        let many: Vec<String> = (0..100).map(|n| format!(".x{n}")).collect();
        let v = json!({ "hide": many, "summary": "가".repeat(500) });
        let i = CleanIdea::from_tool_input(&v, &ok).unwrap();
        assert_eq!(i.hide.len(), MAX_HIDE);
        assert!(i.summary.chars().count() <= MAX_SUMMARY);
    }

    #[test]
    fn idea_needs_something_to_hide() {
        let v = json!({ "hide": ["body"], "summary": "" });
        assert!(CleanIdea::from_tool_input(&v, &ok).is_err(), "쓸 수 있는 선택자가 없으면 오류");
        assert!(CleanIdea::from_tool_input(&json!({ "__invalid_json": "x" }), &ok).is_err());
    }

    #[test]
    fn idea_from_message_needs_the_tool() {
        let m = Message { role: Role::Assistant, blocks: vec![Block::Text("깔끔하네요".into())], raw: None };
        assert!(CleanIdea::from_message(&m, &ok).is_err());
        let m = Message {
            role: Role::Assistant,
            blocks: vec![Block::ToolUse {
                id: "1".into(),
                name: "clean_site".into(),
                input: json!({ "hide": ["#ad"], "summary": "광고" }),
            }],
            raw: None,
        };
        assert_eq!(CleanIdea::from_message(&m, &ok).unwrap().hide, vec!["#ad".to_string()]);
        assert_eq!(clean_tool().name, "clean_site");
        assert!(SYSTEM.contains("clean_site"));
    }
}
