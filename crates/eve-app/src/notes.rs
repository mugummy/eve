//! 메모 (옆 패널): 페이지 주소·제목과 함께 남기는 짧은 글. `notes.txt`에 한 줄에 하나씩 저장한다.
//!
//! 줄 형식: `<번호>\t<시각(유닉스 초)>\t<주소>\t<제목>\t<글>` — 각 칸의 `\`·탭·줄바꿈은 `\\`·`\t`·`\n`으로 바꾼다.
//! 페이지 메모(PDF 메모 포함)는 주소로 묶는다 (`#` 뒤는 같은 페이지로 본다).

/// 메모는 이만큼까지 (넘으면 오래된 것부터 지운다)
pub const MAX_NOTES: usize = 1_000;
/// 메모 하나의 최대 글자 수
pub const MAX_NOTE_LEN: usize = 4_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u64,
    pub at: i64,
    pub url: String,
    pub title: String,
    pub text: String,
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '\t' => o.push_str("\\t"),
            '\n' => o.push_str("\\n"),
            '\r' => {}
            c => o.push(c),
        }
    }
    o
}

fn unesc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('t') => o.push('\t'),
            Some('n') => o.push('\n'),
            Some(c) => o.push(c),
            None => {}
        }
    }
    o
}

/// 파일 글 → 메모들 (잘못된 줄은 버린다)
pub fn parse(text: &str) -> Vec<Note> {
    let mut v: Vec<Note> = text
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.splitn(5, '\t').collect();
            let [id, at, url, title, body] = f[..] else { return None };
            let text: String = unesc(body).chars().take(MAX_NOTE_LEN).collect();
            if text.trim().is_empty() {
                return None;
            }
            Some(Note { id: id.parse().ok()?, at: at.parse().ok()?, url: unesc(url), title: unesc(title), text })
        })
        .collect();
    if v.len() > MAX_NOTES {
        v.drain(..v.len() - MAX_NOTES);
    }
    v
}

pub fn to_text(notes: &[Note]) -> String {
    notes
        .iter()
        .map(|n| format!("{}\t{}\t{}\t{}\t{}\n", n.id, n.at, esc(&n.url), esc(&n.title), esc(&n.text)))
        .collect()
}

/// 같은 페이지인가 (`#` 뒤는 보지 않는다). 빈 주소는 어느 페이지와도 같지 않다
pub fn same_page(a: &str, b: &str) -> bool {
    let cut = |s: &str| s.split('#').next().unwrap_or("").to_string();
    !a.is_empty() && cut(a) == cut(b)
}

/// 메모를 더한다. 빈 글이면 None. 너무 길면 자르고, 너무 많으면 가장 오래된 것을 지운다
pub fn add(notes: &mut Vec<Note>, text: &str, url: &str, title: &str, at: i64) -> Option<u64> {
    let text: String = text.trim().chars().take(MAX_NOTE_LEN).collect();
    if text.is_empty() {
        return None;
    }
    let id = notes.iter().map(|n| n.id).max().map_or(1, |m| m + 1);
    notes.push(Note { id, at, url: url.to_string(), title: title.to_string(), text });
    if notes.len() > MAX_NOTES {
        notes.remove(0);
    }
    Some(id)
}

/// 메모 글을 고친다. 빈 글로 고치면 지운다
pub fn edit(notes: &mut Vec<Note>, id: u64, text: &str) {
    let text: String = text.trim().chars().take(MAX_NOTE_LEN).collect();
    if text.is_empty() {
        notes.retain(|n| n.id != id);
    } else if let Some(n) = notes.iter_mut().find(|n| n.id == id) {
        n.text = text;
    }
}

/// 보여 줄 메모: 새것이 위. `page`가 있으면 그 페이지 메모만
pub fn visible<'a>(notes: &'a [Note], page: Option<&str>) -> Vec<&'a Note> {
    notes.iter().rev().filter(|n| page.is_none_or(|p| same_page(&n.url, p))).collect()
}

/// 언제 남긴 메모인지 짧게 ("방금", "5분 전", "3시간 전", "2일 전", 그보다 오래면 "2026-12-01")
pub fn ago(now: i64, at: i64) -> String {
    let d = (now - at).max(0);
    match d {
        0..60 => "방금".into(),
        60..3_600 => format!("{}분 전", d / 60),
        3_600..86_400 => format!("{}시간 전", d / 3_600),
        86_400..604_800 => format!("{}일 전", d / 86_400),
        _ => {
            // 날짜만 (UTC 기준으로 충분하다)
            let days = at.div_euclid(86_400);
            let (y, m, dd) = civil(days);
            format!("{y}-{m:02}-{dd:02}")
        }
    }
}

/// 1970-01-01부터의 날 수 → (년, 월, 일)
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ago_reads_naturally() {
        assert_eq!(ago(1_000, 990), "방금");
        assert_eq!(ago(1_000, 1_200), "방금", "시계가 뒤로 가도");
        assert_eq!(ago(10_000, 10_000 - 300), "5분 전");
        assert_eq!(ago(100_000, 100_000 - 7_200), "2시간 전");
        assert_eq!(ago(1_000_000, 1_000_000 - 2 * 86_400), "2일 전");
        // 2026-12-01 00:00 UTC
        assert_eq!(ago(1_800_000_000, 1_796_083_200), "2026-12-01");
    }

    #[test]
    fn file_round_trip_keeps_tabs_and_newlines() {
        let mut v = Vec::new();
        add(&mut v, "첫 줄\n둘째\t탭 \\ 역사선", "https://a.test/x#y", "제목\t탭", 100).unwrap();
        add(&mut v, "PDF 메모", "file:///tmp/a.pdf", "", 200).unwrap();
        let back = parse(&to_text(&v));
        assert_eq!(back, v);
        assert_eq!(to_text(&v).lines().count(), 2, "메모 하나는 한 줄");
        // 잘못된 줄·빈 글은 버린다
        assert!(parse("x\t1\tu\tt\t글\n1\t2\tu\n3\t4\tu\tt\t  \n").is_empty());
    }

    #[test]
    fn add_limits_length_and_count() {
        let mut v = Vec::new();
        assert_eq!(add(&mut v, "   ", "", "", 0), None, "빈 글은 더하지 않는다");
        let long = "가".repeat(MAX_NOTE_LEN + 50);
        add(&mut v, &long, "", "", 0).unwrap();
        assert_eq!(v[0].text.chars().count(), MAX_NOTE_LEN);
        for i in 0..MAX_NOTES + 3 {
            add(&mut v, &format!("{i}"), "", "", 0);
        }
        assert_eq!(v.len(), MAX_NOTES);
        assert_eq!(v.last().unwrap().text, format!("{}", MAX_NOTES + 2), "새것은 남고 오래된 것이 빠진다");
        let ids: std::collections::HashSet<u64> = v.iter().map(|n| n.id).collect();
        assert_eq!(ids.len(), v.len(), "번호는 겹치지 않는다");
    }

    #[test]
    fn page_notes_ignore_fragment() {
        let mut v = Vec::new();
        add(&mut v, "하나", "https://a.test/doc.pdf#page=3", "", 1);
        add(&mut v, "둘", "https://b.test/", "", 2);
        add(&mut v, "셋", "https://a.test/doc.pdf", "", 3);
        let page: Vec<&str> =
            visible(&v, Some("https://a.test/doc.pdf#page=9")).iter().map(|n| n.text.as_str()).collect();
        assert_eq!(page, ["셋", "하나"], "새것이 위");
        assert_eq!(visible(&v, None).len(), 3);
        assert!(!same_page("", ""), "주소 없는 메모는 페이지 메모가 아니다");
    }

    #[test]
    fn editing_to_empty_deletes() {
        let mut v = Vec::new();
        let id = add(&mut v, "하나", "", "", 1).unwrap();
        edit(&mut v, id, "고침");
        assert_eq!(v[0].text, "고침");
        edit(&mut v, id, "  ");
        assert!(v.is_empty());
    }
}
