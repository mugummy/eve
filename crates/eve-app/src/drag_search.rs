//! 끌어서 검색 (웨일의 드래그 검색): 페이지에서 고른 글을 끌어 받는 곳이 없는 데 놓으면 새 탭에서 검색하고,
//! 링크를 끌어 놓으면 새 탭에서 연다.

use url::Url;

/// 이만큼은 끌어야 검색·열기 (그보다 짧으면 실수로 누른 것)
pub const MIN_MOVE: f32 = 40.0;
/// 검색어 최대 글자 수
const MAX_QUERY: usize = 200;
/// 칩에 보일 글 길이
const HINT_LEN: usize = 24;

/// 놓았을 때 할 일
#[derive(Clone, Debug, PartialEq)]
pub enum DragAct {
    Search(String),
    Open(Url),
}

/// 열어도 되는 링크 (http·https·file)
pub(crate) fn safe_link(link: Option<&str>) -> Option<Url> {
    let u = Url::parse(link?.trim()).ok()?;
    matches!(u.scheme(), "http" | "https" | "file").then_some(u)
}

/// 검색어: 줄바꿈·탭·겹친 공백을 한 칸으로, 200자까지
pub(crate) fn query(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_QUERY).collect()
}

/// 받는 곳이 없는 데 놓았을 때 할 일. 링크가 먼저, 그다음 글
pub fn action(text: &str, link: Option<&str>, moved: f32) -> Option<DragAct> {
    if moved < MIN_MOVE {
        return None;
    }
    if let Some(u) = safe_link(link) {
        return Some(DragAct::Open(u));
    }
    let q = query(text);
    (!q.is_empty()).then_some(DragAct::Search(q))
}

/// 끄는 동안 마우스 옆에 보일 글
pub fn hint(text: &str, link: Option<&str>) -> Option<String> {
    if safe_link(link).is_some() {
        return Some("새 탭에서 열기".into());
    }
    let q = query(text);
    if q.is_empty() {
        return None;
    }
    let short: String = q.chars().take(HINT_LEN).collect();
    Some(if q.chars().count() > HINT_LEN { format!("검색: {short}…") } else { format!("검색: {short}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_drags_do_nothing() {
        assert_eq!(action("eve", None, 39.0), None, "40 px보다 짧으면 실수로 본다");
        assert_eq!(action("eve", None, 40.0), Some(DragAct::Search("eve".into())));
    }

    #[test]
    fn links_win_over_text_and_only_safe_schemes_open() {
        let u = Url::parse("https://a.test/x").unwrap();
        assert_eq!(action("글", Some("https://a.test/x"), 80.0), Some(DragAct::Open(u)), "링크가 먼저");
        assert_eq!(
            action("글", Some("javascript:alert(1)"), 80.0),
            Some(DragAct::Search("글".into())),
            "위험한 링크는 열지 않고 글로 검색"
        );
        assert_eq!(action("", Some("data:text/html,x"), 80.0), None);
        assert!(matches!(action("", Some("file:///tmp/a.pdf"), 80.0), Some(DragAct::Open(_))));
    }

    #[test]
    fn text_is_tidied() {
        assert_eq!(action("  한 줄\n둘째\t줄  ", None, 80.0), Some(DragAct::Search("한 줄 둘째 줄".into())));
        assert_eq!(action(" \n ", None, 80.0), None, "빈 글은 아무것도");
        let Some(DragAct::Search(q)) = action(&"가".repeat(300), None, 80.0) else { panic!() };
        assert_eq!(q.chars().count(), 200);
    }

    #[test]
    fn hint_says_what_will_happen() {
        assert_eq!(hint("x", Some("https://a.test/")).as_deref(), Some("새 탭에서 열기"));
        assert_eq!(hint("짧은 글", None).as_deref(), Some("검색: 짧은 글"));
        assert_eq!(hint(&"가".repeat(30), None).as_deref(), Some(format!("검색: {}…", "가".repeat(24)).as_str()));
        assert_eq!(hint("", None), None);
    }
}
