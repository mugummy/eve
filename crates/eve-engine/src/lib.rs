//! Eve의 웹 엔진 계층.
//!
//! 앱은 엔진 중립 API(`api`)로만 엔진과 이야기한다. 실제 엔진은 크롬 엔진(CEF, `cef` 기능),
//! 시험에서는 `FakeEngine`. 0.1.0의 Servo 백엔드는 계획 2에서 뺐다.

use std::fmt;
use std::time::Duration;

pub mod api;
#[cfg(feature = "cef")]
pub mod cef_backend;
pub mod drag;
pub mod fake;
pub mod frames;
#[cfg(feature = "cef")]
pub mod headless;
pub mod procs;
pub mod pump;

pub use api::*;
pub use fake::FakeEngine;

#[derive(Debug)]
pub enum EngineError {
    InvalidUrl(String),
    RenderingContext(String),
    Timeout { waited: Duration, stage: &'static str },
    Screenshot(String),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::InvalidUrl(u) => write!(f, "주소를 해석할 수 없습니다: {u}"),
            EngineError::RenderingContext(e) => write!(f, "렌더링 영역을 만들지 못했습니다: {e}"),
            EngineError::Timeout { waited, stage } => {
                write!(f, "{}초 안에 {stage} 단계를 마치지 못했습니다", waited.as_secs())
            }
            EngineError::Screenshot(e) => write!(f, "화면을 캡처하지 못했습니다: {e}"),
        }
    }
}

impl std::error::Error for EngineError {}

/// 사용자가 입력한 문자열을 주소로 바꾼다. 스킴이 없으면 https를 붙인다.
pub fn normalize_url(input: &str) -> Result<String, EngineError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(EngineError::InvalidUrl(input.to_string()));
    }
    let has_scheme = trimmed.contains("://") || trimmed.starts_with("about:") || trimmed.starts_with("data:");
    let candidate = if has_scheme { trimmed.to_string() } else { format!("https://{trimmed}") };
    if candidate.contains(char::is_whitespace) {
        return Err(EngineError::InvalidUrl(input.to_string()));
    }
    Ok(candidate)
}

/// 기본 검색 엔진 (설정은 2단계에서)
pub const SEARCH_URL: &str = "https://duckduckgo.com/?q=";

/// 주소창에 입력한 글을 주소로 바꾼다. 주소처럼 보이지 않으면 검색한다.
///
/// - 스킴이 있으면 그대로 (`https://`, `file://`, `about:`, `data:`)
/// - 공백이 없고 점이 있거나 `localhost`이면 https 주소
/// - 그 밖은 검색어
pub fn resolve_input(input: &str) -> String {
    let t = input.trim();
    let has_scheme = t.contains("://") || t.starts_with("about:") || t.starts_with("data:");
    if has_scheme {
        return t.to_string();
    }
    let host = t.split(['/', '?', '#']).next().unwrap_or("");
    let looks_like_host = !t.contains(char::is_whitespace)
        && (host.contains('.') || host.starts_with("localhost") || host.contains(':'))
        && !host.starts_with('.')
        && !host.ends_with('.');
    if looks_like_host {
        return format!("https://{t}");
    }
    format!("{SEARCH_URL}{}", encode_query(t))
}

/// 글을 늘 검색한다 (주소처럼 보여도 열지 않는다: 페이지에서 고른 글)
pub fn search_url(q: &str) -> String {
    format!("{SEARCH_URL}{}", encode_query(q.trim()))
}

/// 검색어를 URL 쿼리에 넣을 수 있게 퍼센트 인코딩한다 (공백은 +).
fn encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn resolves_urls_and_searches() {
        assert_eq!(resolve_input("servo.org"), "https://servo.org");
        assert_eq!(resolve_input(" localhost:8080/a "), "https://localhost:8080/a");
        assert_eq!(resolve_input("file:///tmp/x.html"), "file:///tmp/x.html");
        assert_eq!(
            resolve_input("러스트 브라우저"),
            "https://duckduckgo.com/?q=%EB%9F%AC%EC%8A%A4%ED%8A%B8+%EB%B8%8C%EB%9D%BC%EC%9A%B0%EC%A0%80"
        );
        assert_eq!(resolve_input("rust"), "https://duckduckgo.com/?q=rust");
        assert_eq!(search_url("example.com"), "https://duckduckgo.com/?q=example.com", "주소처럼 보여도 검색");
        assert_eq!(search_url("javascript:alert(1)"), "https://duckduckgo.com/?q=javascript%3Aalert%281%29");
        assert_eq!(resolve_input("a.b c"), "https://duckduckgo.com/?q=a.b+c");
    }

    use super::*;

    #[test]
    fn adds_https_when_scheme_missing() {
        assert_eq!(normalize_url("example.com").unwrap(), "https://example.com");
        assert_eq!(normalize_url("  servo.org/path ").unwrap(), "https://servo.org/path");
    }

    #[test]
    fn keeps_existing_schemes() {
        assert_eq!(normalize_url("http://a.test").unwrap(), "http://a.test");
        assert_eq!(normalize_url("file:///tmp/x.html").unwrap(), "file:///tmp/x.html");
        assert_eq!(normalize_url("about:blank").unwrap(), "about:blank");
    }

    #[test]
    fn rejects_empty_and_spaces() {
        assert!(normalize_url("   ").is_err());
        assert!(normalize_url("not a url").is_err());
    }
}
