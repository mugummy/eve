//! 위험한 사이트 목록: 공개 악성 코드·피싱 도메인 목록으로 이 컴퓨터 안에서 확인한다 (구글 Safe Browsing 대신).
//!
//! 도메인 하나를 64비트 해시 하나(8바이트)로 정렬해 두고 이분 탐색한다. 방문 주소는 밖으로 보내지 않는다.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// 걸린 까닭
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Threat {
    Malware,
    Phishing,
}

/// 받는 목록 (파일 이름, 주소, 종류)
pub const GUARD_SOURCES: [(&str, &str, Threat); 2] = [
    ("guard-malware", "https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-hosts.txt", Threat::Malware),
    ("guard-phishing", "https://malware-filter.gitlab.io/malware-filter/phishing-filter-hosts.txt", Threat::Phishing),
];

/// 목록을 새로 받는 주기
pub const GUARD_UPDATE_EVERY: Duration = Duration::from_secs(7 * 24 * 3600);

/// 위험한 도메인들 (해시를 정렬해 둔다)
#[derive(Clone, Debug, Default)]
pub struct Guard {
    malware: Vec<u64>,
    phishing: Vec<u64>,
}

/// FNV-1a 64 (Rust 버전이 바뀌어도 같은 값)
fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn norm(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// 목록 한 줄의 호스트 (`0.0.0.0 host`, `127.0.0.1 host`, `host`). 주석·빈 줄은 None
fn line_host(line: &str) -> Option<String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
        return None;
    }
    let mut parts = line.split_whitespace();
    let first = parts.next()?;
    let host = if first == "0.0.0.0" || first == "127.0.0.1" { parts.next()? } else { first };
    let host = norm(host);
    (!host.is_empty() && host != "localhost" && !host.contains('/')).then_some(host)
}

fn hashes(text: &str) -> Vec<u64> {
    let mut v: Vec<u64> = text.lines().filter_map(line_host).map(|h| hash(&h)).collect();
    v.sort_unstable();
    v.dedup();
    v.shrink_to_fit();
    v
}

impl Guard {
    pub fn from_lists(malware: &str, phishing: &str) -> Guard {
        let malware = hashes(malware);
        let phishing: Vec<u64> = hashes(phishing).into_iter().filter(|h| malware.binary_search(h).is_err()).collect();
        Guard { malware, phishing }
    }

    pub fn len(&self) -> usize {
        self.malware.len() + self.phishing.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 가진 메모리 (바이트)
    pub fn heap_bytes(&self) -> usize {
        (self.malware.capacity() + self.phishing.capacity()) * 8
    }

    /// 호스트와 그 상위 도메인(라벨 2개 이상)을 확인한다
    pub fn check(&self, host: &str) -> Option<Threat> {
        let host = norm(host);
        if host.is_empty() || self.is_empty() {
            return None;
        }
        let mut cur = host.as_str();
        let mut first = true;
        loop {
            if first || cur.contains('.') {
                let h = hash(cur);
                if self.malware.binary_search(&h).is_ok() {
                    return Some(Threat::Malware);
                }
                if self.phishing.binary_search(&h).is_ok() {
                    return Some(Threat::Phishing);
                }
            }
            first = false;
            match cur.split_once('.') {
                Some((_, rest)) if rest.contains('.') => cur = rest,
                _ => return None,
            }
        }
    }

    /// 연기 시험용: 호스트 하나를 넣는다
    pub fn add_for_test(&mut self, host: &str, t: Threat) {
        let v = if t == Threat::Malware { &mut self.malware } else { &mut self.phishing };
        let h = hash(&norm(host));
        if let Err(i) = v.binary_search(&h) {
            v.insert(i, h);
        }
    }
}

/// 받은 글이 호스트 목록처럼 보이는가 (오류 페이지를 저장하지 않게)
pub fn looks_like_hosts(text: &str) -> bool {
    text.lines().any(|l| l.starts_with("0.0.0.0 ")) && !text.trim_start().starts_with('<')
}

fn guard_path(dir: &Path, name: &str) -> PathBuf {
    crate::list_path(dir, name)
}

/// 받은 목록이 없거나 오래됐는가
pub fn guard_needs_update(dir: &Path) -> bool {
    GUARD_SOURCES.iter().any(|(name, _, _)| {
        std::fs::metadata(guard_path(dir, name))
            .and_then(|m| m.modified())
            .map(|t| SystemTime::now().duration_since(t).unwrap_or_default() > GUARD_UPDATE_EVERY)
            .unwrap_or(true)
    })
}

/// 받아 둔 목록을 읽는다 (없으면 빈 Guard: 아무것도 막지 않는다)
pub fn guard_load(dir: Option<&Path>) -> Guard {
    let Some(dir) = dir else { return Guard::default() };
    let read = |name: &str| std::fs::read_to_string(guard_path(dir, name)).unwrap_or_default();
    Guard::from_lists(&read(GUARD_SOURCES[0].0), &read(GUARD_SOURCES[1].0))
}

/// 목록을 새로 받는다 (백그라운드 스레드에서). 새 Guard를 돌려준다
pub fn guard_update(dir: &Path) -> Result<Guard, String> {
    for (name, url, _) in GUARD_SOURCES {
        let text = eve_net::get(url, Duration::from_secs(60)).map_err(|e| e.to_string())?;
        if !looks_like_hosts(&text) {
            return Err(format!("{name}: 호스트 목록이 아닙니다"));
        }
        crate::write_atomic(&guard_path(dir, name), text.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(guard_load(Some(dir)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAL: &str =
        "# Title: Malicious Hosts Blocklist\n# License: x\n\n0.0.0.0 bad.test\n127.0.0.1 Worse.Test.\nplain.test\n";
    const PHISH: &str = "# Title: Phishing\n! comment\n0.0.0.0 login-bank.test\n0.0.0.0 bad.test\n";

    #[test]
    fn reads_hosts_formats() {
        let g = Guard::from_lists(MAL, PHISH);
        assert_eq!(g.len(), 4, "주석·빈 줄은 빼고, 두 목록에 다 있는 것은 하나로");
        assert_eq!(g.check("bad.test"), Some(Threat::Malware), "둘 다 있으면 악성");
        assert_eq!(g.check("worse.test"), Some(Threat::Malware), "대문자·끝 점");
        assert_eq!(g.check("plain.test"), Some(Threat::Malware), "맨 호스트 줄");
        assert_eq!(g.check("login-bank.test"), Some(Threat::Phishing));
    }

    #[test]
    fn subdomains_match_but_not_siblings_or_parents() {
        let g = Guard::from_lists(MAL, PHISH);
        assert_eq!(g.check("a.b.login-bank.test"), Some(Threat::Phishing), "하위 도메인");
        assert_eq!(g.check("WWW.Bad.Test."), Some(Threat::Malware));
        assert_eq!(g.check("good.test"), None, "형제");
        assert_eq!(g.check("test"), None, "상위");
        assert_eq!(g.check("bad.test.example"), None, "다른 곳 밑");
        assert_eq!(g.check("notbad.test"), None, "이름 끝만 같음");
        assert_eq!(g.check(""), None);
    }

    #[test]
    fn empty_guard_blocks_nothing() {
        let g = Guard::default();
        assert!(g.is_empty());
        assert_eq!(g.check("bad.test"), None);
    }

    #[test]
    fn eight_bytes_per_host() {
        let text: String = (0..10_000).map(|i| format!("0.0.0.0 h{i}.test\n")).collect();
        let g = Guard::from_lists(&text, "");
        assert_eq!(g.len(), 10_000);
        assert!(g.heap_bytes() <= 10_000 * 8 + 64, "{}", g.heap_bytes());
    }

    #[test]
    fn error_pages_are_not_lists() {
        assert!(looks_like_hosts(MAL));
        assert!(looks_like_hosts("0.0.0.0 a.test\n"));
        assert!(!looks_like_hosts("<!DOCTYPE html><html>Not found</html>"));
        assert!(!looks_like_hosts(""));
    }

    #[test]
    fn test_hosts_can_be_added() {
        let mut g = Guard::default();
        g.add_for_test("localhost", Threat::Phishing);
        assert_eq!(g.check("localhost"), Some(Threat::Phishing), "라벨 하나짜리도 정확히 같으면");
    }

    #[test]
    fn load_without_files_is_empty() {
        let dir = std::env::temp_dir().join(format!("eve-guard-{}", std::process::id()));
        assert!(guard_load(Some(&dir)).is_empty());
        assert!(guard_load(None).is_empty());
        assert!(guard_needs_update(&dir));
    }
}
