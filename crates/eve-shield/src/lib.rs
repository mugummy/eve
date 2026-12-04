//! Eve 광고·추적 차단 (`docs/plan.md` 5장).
//!
//! - 필터 엔진: Brave의 `adblock` 크레이트 (Rust, MPL-2.0). EasyList + EasyPrivacy로 약 7 MB, 요청 검사 1회 약 1µs
//! - 요청 차단: Servo가 리소스를 받기 전에 묻는 `load_web_resource`에서 막는다 (페이지 자체 이동은 막지 않는다)
//! - 요소 숨기기: 페이지마다 숨길 CSS 선택자를 모아 `<style>`로 넣는다
//! - 필터 목록은 일주일마다 새로 받고, 컴파일한 엔진을 캐시해 다음 시작은 수 ms 안에 끝난다
//! - 목록을 아직 못 받았으면 직접 만든 작은 기본 목록(잘 알려진 광고·추적 도메인)을 쓴다

pub mod guard;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;

/// 기본 필터 목록 (이름, 주소)
pub const SOURCES: [(&str, &str); 2] = [
    ("easylist", "https://easylist.to/easylist/easylist.txt"),
    ("easyprivacy", "https://easylist.to/easylist/easyprivacy.txt"),
];

/// 목록을 새로 받는 주기
pub const UPDATE_EVERY: Duration = Duration::from_secs(7 * 24 * 3600);

/// 목록을 받기 전에 쓰는 기본 목록: 잘 알려진 광고·추적 도메인만 (직접 작성)
pub const FALLBACK: &str = "\
||doubleclick.net^
||googlesyndication.com^
||googleadservices.com^
||google-analytics.com^
||googletagmanager.com^
||googletagservices.com^
||adservice.google.com^
||amazon-adsystem.com^
||adnxs.com^
||criteo.com^
||criteo.net^
||taboola.com^
||outbrain.com^
||scorecardresearch.com^
||quantserve.com^
||hotjar.com^
||mixpanel.com^
||segment.io^
||facebook.net/en_US/fbevents.js
||connect.facebook.net^$third-party
||ads-twitter.com^
||analytics.tiktok.com^
||adform.net^
||pubmatic.com^
||rubiconproject.com^
||openx.net^
||casalemedia.com^
||moatads.com^
";

pub struct Shield {
    engine: Engine,
    /// 전체 켬/끔
    pub enabled: bool,
    /// 차단하지 않을 사이트 (호스트)
    allow: BTreeSet<String>,
    /// 어떤 목록으로 만든 엔진인가 (표시용)
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// 받은 필터 목록
    Lists,
    /// 기본 목록 (아직 못 받음)
    Fallback,
}

impl Shield {
    /// 필터 목록 글들로 만든다
    pub fn from_lists(texts: Vec<String>) -> Self {
        let mut set = FilterSet::new(false);
        for t in texts {
            set.add_filter_list(t, ParseOptions::default());
        }
        Shield {
            engine: Engine::new_with_filter_set(set),
            enabled: true,
            allow: BTreeSet::new(),
            source: Source::Lists,
        }
    }

    pub fn fallback() -> Self {
        let mut s = Shield::from_lists(vec![FALLBACK.to_string()]);
        s.source = Source::Fallback;
        s
    }

    /// 캐시에서 (수 ms). 크레이트 버전이 바뀌어 못 읽으면 None
    pub fn from_cache(bytes: &[u8]) -> Option<Self> {
        let mut engine = Engine::default();
        engine.deserialize(bytes).ok()?;
        Some(Shield { engine, enabled: true, allow: BTreeSet::new(), source: Source::Lists })
    }

    pub fn to_cache(&self) -> Vec<u8> {
        self.engine.serialize()
    }

    pub fn allowed_sites(&self) -> impl Iterator<Item = &String> {
        self.allow.iter()
    }

    pub fn set_allowed(&mut self, host: &str, allowed: bool) {
        if allowed {
            self.allow.insert(host.to_string());
        } else {
            self.allow.remove(host);
        }
    }

    /// 이 페이지에서 차단이 켜져 있는가 (전체 켬이고, 허용 목록에 없음)
    pub fn active_on(&self, page_url: &str) -> bool {
        self.enabled && !self.allow.contains(&host_of(page_url))
    }

    /// `page_url` 페이지가 `url`을 받으려 할 때 막아야 하는가.
    /// `destination`은 Servo의 요청 종류 이름 (`Script`, `Image` 등)
    pub fn should_block(&self, url: &str, page_url: &str, destination: &str) -> bool {
        if !self.active_on(page_url) || !(url.starts_with("http://") || url.starts_with("https://")) {
            return false;
        }
        match Request::new(url, page_url, request_type(destination), "GET") {
            Ok(r) => self.engine.check_network_request(&r).should_block(),
            Err(_) => false,
        }
    }

    /// 이 페이지에서 숨길 요소의 CSS (`선택자,…{display:none!important}`). 없으면 None
    pub fn hide_css(&self, page_url: &str) -> Option<String> {
        if !self.active_on(page_url) {
            return None;
        }
        let r = self.engine.url_cosmetic_resources(page_url);
        if r.hide_selectors.is_empty() {
            return None;
        }
        let mut sel: Vec<&String> = r.hide_selectors.iter().collect();
        sel.sort();
        // 선택자 하나가 잘못되면 규칙 전체가 무시되므로 100개씩 나눈다
        let css: Vec<String> = sel
            .chunks(100)
            .map(|c| {
                format!("{}{{display:none!important}}", c.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(","))
            })
            .collect();
        Some(css.join("\n"))
    }
}

/// 페이지에 쓰인 클래스·ID를 모아 알리는 스크립트 (결과: `__eve_cls__:클래스 …|아이디 …`)
pub const COLLECT_JS: &str = "(function(){try{var c={},d={},n=0;\
var all=document.querySelectorAll('[class],[id]');for(var i=0;i<all.length&&n<4000;i++){var e=all[i];\
if(e.id&&!d[e.id]){d[e.id]=1;n++;}var l=e.classList;if(l)for(var j=0;j<l.length;j++){if(!c[l[j]]){c[l[j]]=1;n++;}}}\
console.log('__eve_cls__:'+Object.keys(c).join(' ')+'|'+Object.keys(d).join(' '));}catch(e){}})()";

/// `COLLECT_JS`가 보낸 글 → (클래스들, 아이디들)
pub fn parse_collected(msg: &str) -> Option<(Vec<String>, Vec<String>)> {
    let rest = msg.strip_prefix("__eve_cls__:")?;
    let (c, i) = rest.split_once('|')?;
    let words = |s: &str| s.split_whitespace().take(4000).map(str::to_string).collect::<Vec<_>>();
    Some((words(c), words(i)))
}

impl Shield {
    /// 어느 사이트에나 쓰는 클래스·ID 숨기기 규칙 중 이 페이지에 해당하는 것 (Brave와 같은 방식)
    pub fn generic_css(&self, page_url: &str, classes: &[String], ids: &[String]) -> Option<String> {
        if !self.active_on(page_url) {
            return None;
        }
        let r = self.engine.url_cosmetic_resources(page_url);
        if r.generichide {
            return None;
        }
        let sel = self.engine.hidden_class_id_selectors(classes, ids, &r.exceptions);
        if sel.is_empty() {
            return None;
        }
        let css: Vec<String> = sel.chunks(100).map(|c| format!("{}{{display:none!important}}", c.join(","))).collect();
        Some(css.join("\n"))
    }
}

/// Servo 요청 종류 → adblock 요청 종류
pub fn request_type(destination: &str) -> &'static str {
    match destination {
        "Script" | "Worker" | "SharedWorker" | "ServiceWorker" | "AudioWorklet" | "PaintWorklet" => "script",
        "Style" | "Xslt" => "stylesheet",
        "Image" => "image",
        "Font" => "font",
        "Audio" | "Video" | "Track" => "media",
        "Frame" | "IFrame" => "sub_frame",
        "Document" => "document",
        "Object" | "Embed" => "object",
        "None" | "Json" => "xmlhttprequest",
        _ => "other",
    }
}

/// 주소의 호스트 (`www.` 포함 그대로). 못 읽으면 빈 글
pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or("");
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = if host.starts_with('[') { host } else { host.split(':').next().unwrap_or(host) };
    host.to_ascii_lowercase()
}

/// 필터 파일 위치: `<프로필>/filters/`
pub fn list_path(dir: &Path, name: &str) -> PathBuf {
    dir.join("filters").join(format!("{name}.txt"))
}

pub fn cache_path(dir: &Path) -> PathBuf {
    dir.join("filters").join("engine.dat")
}

/// 받은 목록이 없거나 오래됐는가
pub fn needs_update(dir: &Path) -> bool {
    SOURCES.iter().any(|(name, _)| {
        std::fs::metadata(list_path(dir, name))
            .and_then(|m| m.modified())
            .map(|t| SystemTime::now().duration_since(t).unwrap_or_default() > UPDATE_EVERY)
            .unwrap_or(true)
    })
}

/// 시작할 때: 캐시 → 받아 둔 목록 → 기본 목록 순서로
pub fn load(dir: Option<&Path>) -> Shield {
    if let Some(dir) = dir {
        if let Ok(bytes) = std::fs::read(cache_path(dir))
            && let Some(s) = Shield::from_cache(&bytes)
        {
            return s;
        }
        let texts: Vec<String> =
            SOURCES.iter().filter_map(|(name, _)| std::fs::read_to_string(list_path(dir, name)).ok()).collect();
        if !texts.is_empty() {
            let s = Shield::from_lists(texts);
            let _ = write_atomic(&cache_path(dir), &s.to_cache());
            return s;
        }
    }
    Shield::fallback()
}

/// 목록을 새로 받고 엔진 캐시를 다시 만든다 (백그라운드 스레드에서 부른다). 받은 목록 수를 돌려준다
pub fn update(dir: &Path) -> Result<usize, String> {
    let mut got = 0;
    for (name, url) in SOURCES {
        let text = eve_net::get(url, Duration::from_secs(60)).map_err(|e| e.to_string())?;
        // 필터 목록인지 간단히 확인 (오류 페이지를 저장하지 않게)
        if !text.starts_with("[Adblock") && !text.contains("\n||") {
            return Err(format!("{name}: 필터 목록이 아닙니다"));
        }
        write_atomic(&list_path(dir, name), text.as_bytes()).map_err(|e| e.to_string())?;
        got += 1;
    }
    let texts: Vec<String> =
        SOURCES.iter().filter_map(|(name, _)| std::fs::read_to_string(list_path(dir, name)).ok()).collect();
    let s = Shield::from_lists(texts);
    write_atomic(&cache_path(dir), &s.to_cache()).map_err(|e| e.to_string())?;
    Ok(got)
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_blocks_known_trackers_only() {
        let s = Shield::fallback();
        let page = "https://news.example/article";
        assert!(s.should_block("https://www.googletagmanager.com/gtm.js?id=1", page, "Script"));
        assert!(s.should_block("https://stats.g.doubleclick.net/x", page, "Image"));
        assert!(!s.should_block("https://news.example/app.js", page, "Script"));
        assert!(!s.should_block("data:image/png;base64,AA", page, "Image"));
    }

    #[test]
    fn allow_list_and_switch() {
        let mut s = Shield::fallback();
        let page = "https://www.mysite.test/";
        let ad = "https://securepubads.g.doubleclick.net/gpt.js";
        assert!(s.should_block(ad, page, "Script"));
        s.set_allowed("www.mysite.test", true);
        assert!(!s.should_block(ad, page, "Script"));
        assert!(s.should_block(ad, "https://other.test/", "Script"));
        s.enabled = false;
        assert!(!s.should_block(ad, "https://other.test/", "Script"));
    }

    #[test]
    fn cosmetic_css() {
        let s = Shield::from_lists(vec!["news.example##.ad-banner\n##.sponsored-box\n".into()]);
        let css = s.hide_css("https://news.example/").expect("숨길 것");
        assert!(css.contains(".ad-banner") && css.ends_with("{display:none!important}"));
        let other = s.hide_css("https://other.example/").unwrap_or_default();
        assert!(!other.contains(".ad-banner"), "사이트 전용 규칙은 그 사이트에만");
    }

    #[test]
    fn generic_class_rules() {
        let s = Shield::from_lists(vec![
            "##.adsbygoogle\n###top-ad\n##.ok-but-excepted\nfine.test#@#.ok-but-excepted\n".into(),
        ]);
        let (c, i) = parse_collected("__eve_cls__:box adsbygoogle ok-but-excepted|main top-ad").unwrap();
        let css = s.generic_css("https://news.test/", &c, &i).expect("숨길 것");
        assert!(css.contains(".adsbygoogle") && css.contains("#top-ad"));
        let css = s.generic_css("https://fine.test/", &c, &i).unwrap_or_default();
        assert!(!css.contains("ok-but-excepted"), "예외 규칙은 지킨다");
        assert!(parse_collected("nope").is_none());
    }

    #[test]
    fn cache_round_trip() {
        let s = Shield::fallback();
        let back = Shield::from_cache(&s.to_cache()).expect("캐시");
        assert!(back.should_block("https://www.google-analytics.com/a.js", "https://x.test/", "Script"));
        assert!(Shield::from_cache(b"garbage").is_none());
    }

    #[test]
    fn hosts_and_types() {
        assert_eq!(host_of("https://User@WWW.Example.com:8443/a?b"), "www.example.com");
        assert_eq!(host_of("about:blank"), "");
        assert_eq!(request_type("IFrame"), "sub_frame");
        assert_eq!(request_type("None"), "xmlhttprequest");
    }

    /// 실제로 받는다 (네트워크 필요): cargo test -p eve-shield -- --ignored
    #[test]
    #[ignore]
    fn real_update() {
        let dir = std::env::temp_dir().join(format!("eve-shield-net-{}", std::process::id()));
        let t = std::time::Instant::now();
        assert_eq!(update(&dir).expect("받기"), 2);
        let s = load(Some(&dir));
        eprintln!(
            "받기+컴파일 {:?}, 캐시 {} KB",
            t.elapsed(),
            std::fs::metadata(cache_path(&dir)).unwrap().len() / 1024
        );
        assert!(s.should_block(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://n.test/",
            "Script"
        ));
        assert!(!needs_update(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn load_prefers_cache_then_lists_then_fallback() {
        let dir = std::env::temp_dir().join(format!("eve-shield-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load(Some(&dir)).source, Source::Fallback);
        assert!(needs_update(&dir));
        write_atomic(&list_path(&dir, "easylist"), b"[Adblock Plus 2.0]\n||ads.example^\n").unwrap();
        let s = load(Some(&dir));
        assert_eq!(s.source, Source::Lists);
        assert!(s.should_block("https://ads.example/x.js", "https://a.test/", "Script"));
        assert!(cache_path(&dir).exists(), "처음 읽을 때 캐시를 만든다");
        let _ = std::fs::remove_dir_all(dir);
    }
}
