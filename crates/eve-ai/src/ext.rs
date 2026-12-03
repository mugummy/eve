//! AI가 만든 확장 (사용자 스크립트).
//!
//! - 만들기: 모델에게 [`save_tool`]을 주고 원하는 기능을 말로 설명한다 → 이름·설명·적용 사이트·JS·CSS
//! - 설치 전 검토: [`permissions`]가 코드에서 쓰는 기능(네트워크·저장소·쿠키·입력값 등)을 찾아 보여 준다
//! - 실행: [`page_script`]가 켜진 확장 중 주소가 맞는 것만 감싸서 넣는다 (한 번만, 오류는 삼킨다)
//!
//! 격리 한계: 확장 코드는 페이지와 같은 JS 환경에서 돈다. 권한 표시는 코드 검토를 돕는 것이지
//! 강제 장치가 아니다. 그래서 설치 전에 코드를 보여 주고 사용자가 승인해야만 설치한다.

use serde_json::{Value, json};

use crate::Tool;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    /// 파일·스크립트 이름에 쓰는 짧은 영문 id
    pub id: String,
    pub name: String,
    pub description: String,
    /// 적용할 주소 패턴 (`*://*.example.com/*`, `<all_urls>`)
    pub matches: Vec<String>,
    pub js: String,
    pub css: String,
    pub enabled: bool,
    /// 만들 때 사용자가 한 말 (다시 만들기에 쓴다)
    pub request: String,
    /// 브라우저 코드 (QuickJS 확장 실행기에서 돈다, `eve_ext`). 없으면 빈 글
    pub background: String,
    /// 브라우저 코드가 쓰는 권한 (`eve_ext::PERMS`의 이름)
    pub perms: Vec<String>,
}

pub const GENERATOR_SYSTEM: &str = "\
You write small browser extensions for the Eve web browser. The user describes what they want; \
you call save_extension exactly once with a complete, working extension.

An extension has two optional parts; use only the parts the feature needs:
- Page part (js, css, matches): runs inside matching web pages.
- Browser part (background, perms): works with the browser itself (tabs, spaces, a button with a panel, \
command palette entries, shortcuts, notices, timers, its own settings). It is described after the rules.
Leave js, css and background as empty strings and matches as an empty array when that part is not used.

Rules:
- js runs once on every matching page after the DOM is ready, as plain modern JavaScript in the page itself \
(no extension APIs, no imports, no external libraries).
- Pages change after load: use a MutationObserver (debounced) when the feature must also apply to content that \
appears later.
- Keep permissions minimal: narrowest matches that work; do not use fetch, XMLHttpRequest, cookies or storage \
unless the feature truly needs them; never send page data anywhere.
- css is optional extra CSS for the matching pages (empty string if not needed).
- name: short Korean name. description: one Korean sentence describing what it does.
- Be careful and defensive: check elements exist; never throw on pages that look different.
- If the request is unclear, make reasonable choices and mention them in description.
- Neither part may collect passwords, payment details or personal data, or send anything to a server.
";

/// AI에게 주는 전체 설명 (확장 만들기 규칙 + 브라우저 API)
pub fn generator_system() -> &'static str {
    static S: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    S.get_or_init(|| format!("{GENERATOR_SYSTEM}\n{}", eve_ext::API_DOC))
}

pub fn save_tool() -> Tool {
    Tool {
        name: "save_extension".into(),
        description: "Save the finished extension so the user can review and install it.".into(),
        schema: json!({
            "type": "object",
            "properties": {
                "name": { "type": "string" },
                "description": { "type": "string" },
                "matches": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "URL match patterns like *://*.youtube.com/* or <all_urls>"
                },
                "js": { "type": "string", "description": "Content script source, or empty" },
                "css": { "type": "string", "description": "Extra CSS, or empty" },
                "background": { "type": "string", "description": "Browser code using the eve API, or empty" },
                "perms": {
                    "type": "array",
                    "items": { "type": "string", "enum": eve_ext::PERMS.iter().map(|p| p.0).collect::<Vec<_>>() },
                    "description": "Permissions the browser code uses"
                }
            },
            "required": ["name", "description", "matches", "js", "css", "background", "perms"],
            "additionalProperties": false
        }),
    }
}

impl Extension {
    /// `save_extension` 도구 입력으로 만든다
    pub fn from_tool_input(v: &Value, request: &str) -> Result<Extension, String> {
        if v.get("__invalid_json").is_some() {
            return Err("확장 내용이 올바른 JSON이 아닙니다".into());
        }
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let name = s("name").filter(|n| !n.trim().is_empty()).ok_or("이름이 없습니다")?;
        let js = s("js").unwrap_or_default();
        let css = s("css").unwrap_or_default();
        let background = s("background").unwrap_or_default();
        let page = !(js.trim().is_empty() && css.trim().is_empty());
        if !page && background.trim().is_empty() {
            return Err("코드가 비어 있습니다".into());
        }
        let mut perms: Vec<String> = vec![];
        for p in v.get("perms").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if !eve_ext::perm_known(p) {
                return Err(format!("모르는 권한: {p}"));
            }
            if !perms.iter().any(|x| x == p) {
                perms.push(p.to_string());
            }
        }
        let matches: Vec<String> = v
            .get("matches")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter().filter_map(Value::as_str).map(|m| m.trim().to_string()).filter(|m| !m.is_empty()).collect()
            })
            .unwrap_or_default();
        if page && matches.is_empty() {
            return Err("적용할 사이트가 없습니다".into());
        }
        for m in &matches {
            if !valid_pattern(m) {
                return Err(format!("주소 패턴이 올바르지 않습니다: {m}"));
            }
        }
        Ok(Extension {
            id: slug(&name),
            name: name.trim().to_string(),
            description: s("description").unwrap_or_default().trim().to_string(),
            matches,
            js,
            css,
            enabled: true,
            request: request.to_string(),
            background,
            perms,
        })
    }

    /// 확장 실행기에 올릴 내용 (브라우저 코드가 없으면 None)
    pub fn spec(&self) -> Option<eve_ext::Spec> {
        (!self.background.trim().is_empty()).then(|| eve_ext::Spec {
            id: self.id.clone(),
            name: self.name.clone(),
            code: self.background.clone(),
            perms: self.perms.clone(),
        })
    }

    pub fn applies_to(&self, url: &str) -> bool {
        self.matches.iter().any(|m| matches_url(m, url))
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "description": self.description, "matches": self.matches,
            "js": self.js, "css": self.css, "enabled": self.enabled, "request": self.request,
            "background": self.background, "perms": self.perms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Extension> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let id = s("id");
        if id.is_empty() {
            return None;
        }
        Some(Extension {
            id,
            name: s("name"),
            description: s("description"),
            matches: v
                .get("matches")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default(),
            js: s("js"),
            css: s("css"),
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            request: s("request"),
            background: s("background"),
            perms: v
                .get("perms")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default(),
        })
    }
}

/// 확장 목록 ↔ 파일 내용 (JSON 배열)
pub fn save_all(list: &[Extension]) -> String {
    serde_json::to_string_pretty(&Value::Array(list.iter().map(Extension::to_json).collect())).unwrap_or_default()
}

pub fn load_all(text: &str) -> Vec<Extension> {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| v.as_array().map(|a| a.iter().filter_map(Extension::from_json).collect()))
        .unwrap_or_default()
}

/// 이름에서 짧은 영문 id ("유튜브 쇼츠 숨기기" → "ext-3f2a…")
fn slug(name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    // 이름이 같아도 겹치지 않게 짧은 해시를 붙인다
    let mut h: u32 = 2166136261;
    for b in name.bytes().chain(now_nanos().to_le_bytes()) {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let base: String = ascii.chars().take(24).collect();
    if base.is_empty() { format!("ext-{h:08x}") } else { format!("{base}-{:04x}", h & 0xffff) }
}

fn now_nanos() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

fn valid_pattern(p: &str) -> bool {
    if p == "<all_urls>" {
        return true;
    }
    let Some((scheme, rest)) = p.split_once("://") else { return false };
    matches!(scheme, "*" | "http" | "https") && !rest.is_empty() && !rest.starts_with('/')
}

/// 주소 패턴 맞추기 (Chrome 확장의 match 패턴과 같은 모양)
/// - `<all_urls>`: 모든 http(s)
/// - `*://*.example.com/*`: example.com과 그 하위 도메인, 모든 경로
/// - 경로의 `*`는 아무 글자나
pub fn matches_url(pattern: &str, url: &str) -> bool {
    let Some((u_scheme, u_rest)) = url.split_once("://") else { return false };
    if u_scheme != "http" && u_scheme != "https" {
        return false;
    }
    if pattern == "<all_urls>" {
        return true;
    }
    let Some((p_scheme, p_rest)) = pattern.split_once("://") else { return false };
    if p_scheme != "*" && p_scheme != u_scheme {
        return false;
    }
    let (p_host, p_path) = p_rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((p_rest, "/*".into()));
    let (u_hostport, u_path) =
        u_rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((u_rest, "/".into()));
    let u_host = u_hostport.rsplit_once('@').map(|(_, h)| h).unwrap_or(u_hostport);
    let u_host = u_host.split(':').next().unwrap_or("").to_lowercase();
    let p_host = p_host.split(':').next().unwrap_or("").to_lowercase();
    let host_ok = if p_host == "*" {
        true
    } else if let Some(base) = p_host.strip_prefix("*.") {
        u_host == base || u_host.ends_with(&format!(".{base}"))
    } else {
        u_host == p_host
    };
    host_ok && glob(&p_path, &u_path)
}

/// `*`만 아는 단순한 글자 맞추기
fn glob(p: &str, s: &str) -> bool {
    let parts: Vec<&str> = p.split('*').collect();
    if parts.len() == 1 {
        return p == s;
    }
    let mut rest = s;
    if !rest.starts_with(parts[0]) {
        return false;
    }
    rest = &rest[parts[0].len()..];
    for (i, part) in parts.iter().enumerate().skip(1) {
        if i == parts.len() - 1 {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// 알아 두면 되는 것
    Info,
    /// 주의해서 볼 것
    Caution,
    /// 개인 정보가 밖으로 나갈 수 있는 것
    Danger,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permission {
    pub level: Level,
    pub label: String,
}

/// 코드에서 쓰는 기능을 찾아 사람이 읽을 권한 목록으로 (위험한 것부터)
pub fn permissions(ext: &Extension) -> Vec<Permission> {
    let js = &ext.js;
    let has = |words: &[&str]| words.iter().any(|w| js.contains(w));
    let mut out = Vec::new();
    let mut add = |level, label: &str| out.push(Permission { level, label: label.to_string() });
    let sites = if ext.matches.iter().any(|m| m == "<all_urls>" || m.starts_with("*://*/") || m == "*://*/*") {
        "모든 사이트에서 실행".to_string()
    } else {
        let hosts: Vec<String> = ext
            .matches
            .iter()
            .map(|m| {
                m.split("://").nth(1).unwrap_or(m).split('/').next().unwrap_or("").trim_start_matches("*.").to_string()
            })
            .collect();
        format!("실행할 사이트: {}", hosts.join(", "))
    };
    let all_sites = sites.starts_with("모든");
    let network = has(&["fetch(", "XMLHttpRequest", "WebSocket", "sendBeacon", "EventSource", "new Image("]);
    if network {
        add(Level::Danger, "인터넷으로 데이터를 보내거나 받습니다");
    }
    if has(&["document.cookie"]) {
        add(Level::Danger, "쿠키(로그인 정보)를 읽거나 씁니다");
    }
    if has(&["password", "type=\"password\"", "type='password'"]) {
        add(Level::Danger, "비밀번호 칸을 다룹니다");
    }
    if has(&["eval(", "new Function", "setTimeout(\"", "setTimeout('"]) {
        add(Level::Danger, "글을 코드로 실행합니다 (eval)");
    }
    if has(&[".value", "FormData", "addEventListener('input'", "addEventListener(\"input\"", "keydown", "keypress"]) {
        add(Level::Caution, "입력한 글이나 키 입력을 읽습니다");
    }
    if has(&["localStorage", "sessionStorage", "indexedDB"]) {
        add(Level::Caution, "이 사이트의 저장소에 기록합니다");
    }
    if has(&["navigator.clipboard", "execCommand('copy')", "execCommand(\"copy\")"]) {
        add(Level::Caution, "클립보드를 씁니다");
    }
    if has(&["location.href =", "location.href=", "location.assign", "location.replace", "window.open"]) {
        add(Level::Caution, "다른 페이지로 이동하거나 창을 엽니다");
    }
    let page = !(ext.js.trim().is_empty() && ext.css.trim().is_empty());
    if page {
        add(if all_sites { Level::Caution } else { Level::Info }, &sites);
    }
    if !ext.background.trim().is_empty() {
        for name in &ext.perms {
            if let Some((_, label, lv)) = eve_ext::PERMS.iter().find(|p| p.0 == name.as_str()) {
                let level = match lv {
                    eve_ext::Level::Caution => Level::Caution,
                    eve_ext::Level::Info => Level::Info,
                };
                add(level, label);
            }
        }
    }
    if !ext.css.trim().is_empty() {
        add(Level::Info, "페이지 모양을 바꿉니다 (CSS)");
    }
    if has(&["MutationObserver"]) {
        add(Level::Info, "페이지가 바뀔 때마다 다시 적용합니다");
    }
    out.sort_by_key(|p| match p.level {
        Level::Danger => 0,
        Level::Caution => 1,
        Level::Info => 2,
    });
    out
}

/// 이 주소에 넣을 스크립트 (켜진 확장 중 맞는 것만). 없으면 `None`
pub fn page_script(list: &[Extension], url: &str) -> Option<String> {
    let mut js = String::new();
    for e in list.iter().filter(|e| e.enabled && e.applies_to(url)) {
        let id = serde_json::to_string(&e.id).unwrap_or_default();
        let css = serde_json::to_string(&e.css).unwrap_or_default();
        js.push_str(&format!(
            "(function(){{var k='__eveExt_'+{id};if(window[k])return;window[k]=1;\
var css={css};if(css){{var s=document.createElement('style');s.setAttribute('data-eve-ext',{id});s.textContent=css;\
(document.head||document.documentElement).appendChild(s);}}\
var run=function(){{try{{(function(){{\n{body}\n}})();}}catch(e){{console.log('__eve_ext_err__ '+{id}+' '+e);}}}};\
if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',run);else run();}})();\n",
            body = e.js
        ));
    }
    if js.is_empty() { None } else { Some(js) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ext(matches: &[&str], js: &str) -> Extension {
        Extension {
            id: "t".into(),
            name: "테스트".into(),
            description: String::new(),
            matches: matches.iter().map(|s| s.to_string()).collect(),
            js: js.into(),
            css: String::new(),
            enabled: true,
            request: String::new(),
            background: String::new(),
            perms: vec![],
        }
    }

    #[test]
    fn tool_input_reads_background_and_perms() {
        let v = json!({"name":"탭 정리","description":"d","matches":[],"js":"","css":"","background":"eve.on('start',()=>{})","perms":["tabs.read","tabs.write","tabs.read"]});
        let e = Extension::from_tool_input(&v, "").unwrap();
        assert_eq!(e.perms, vec!["tabs.read".to_string(), "tabs.write".to_string()]);
        assert_eq!(e.background, "eve.on('start',()=>{})");
        let s = e.spec().unwrap();
        assert_eq!((s.id, s.code, s.perms.len()), (e.id.clone(), e.background.clone(), 2));
        let bad = json!({"name":"a","description":"","matches":[],"js":"","css":"","background":"x()","perms":["net"]});
        assert_eq!(Extension::from_tool_input(&bad, ""), Err("모르는 권한: net".to_string()));
    }

    #[test]
    fn old_extension_files_still_load() {
        let old = r#"[{"id":"a-1","name":"A","description":"","matches":["<all_urls>"],"js":"x()","css":"","enabled":true,"request":""}]"#;
        let l = load_all(old);
        assert_eq!(l.len(), 1);
        assert!(l[0].background.is_empty() && l[0].perms.is_empty());
        assert!(l[0].spec().is_none());
        let mut e = l[0].clone();
        e.background = "eve.on('start',()=>{})".into();
        e.perms = vec!["ui".into()];
        assert_eq!(load_all(&save_all(std::slice::from_ref(&e))), vec![e]);
    }

    #[test]
    fn permissions_list_declared_browser_rights() {
        let mut e = ext(&[], "");
        e.background = "eve.tabs.list()".into();
        e.perms = vec!["ui".into(), "tabs.read".into()];
        let p = permissions(&e);
        assert!(p.iter().any(|x| x.label == "열린 탭의 주소와 제목을 읽음" && x.level == Level::Caution));
        assert!(p.iter().any(|x| x.label == "버튼·패널·팔레트 명령" && x.level == Level::Info));
        // 페이지 스크립트가 없으면 사이트 줄도 없다
        assert!(!p.iter().any(|x| x.label.contains("사이트")));
    }

    #[test]
    fn empty_page_and_browser_code_is_rejected() {
        let none = json!({"name":"a","description":"","matches":[],"js":"","css":"","background":" ","perms":[]});
        assert!(Extension::from_tool_input(&none, "").is_err());
        let page_no_sites =
            json!({"name":"a","description":"","matches":[],"js":"x()","css":"","background":"","perms":[]});
        assert!(Extension::from_tool_input(&page_no_sites, "").is_err());
        let both = json!({"name":"a","description":"","matches":["<all_urls>"],"js":"x()","css":"","background":"eve.on('start',()=>{})","perms":["ui"]});
        assert!(Extension::from_tool_input(&both, "").is_ok());
    }

    #[test]
    fn match_patterns() {
        assert!(matches_url("*://*.youtube.com/*", "https://www.youtube.com/watch?v=1"));
        assert!(matches_url("*://*.youtube.com/*", "https://youtube.com/"));
        assert!(!matches_url("*://*.youtube.com/*", "https://notyoutube.com/"));
        assert!(!matches_url("*://*.youtube.com/*", "https://youtube.com.evil.io/"));
        assert!(matches_url("https://example.com/news/*", "https://example.com/news/1"));
        assert!(!matches_url("https://example.com/news/*", "http://example.com/news/1"));
        assert!(!matches_url("https://example.com/news/*", "https://example.com/other"));
        assert!(matches_url("*://example.com/*", "http://example.com:8080/a"));
        assert!(matches_url("<all_urls>", "http://a.b/"));
        assert!(!matches_url("<all_urls>", "about:blank"));
        assert!(!matches_url("*://*/*", "file:///etc"));
        assert!(matches_url("*://*/*", "https://x.y/z"));
    }

    #[test]
    fn tool_input_is_validated() {
        let ok = json!({"name":"쇼츠 숨기기","description":"d","matches":["*://*.youtube.com/*"],"js":"x()","css":""});
        let e = Extension::from_tool_input(&ok, "쇼츠 숨겨 줘").unwrap();
        assert_eq!(e.name, "쇼츠 숨기기");
        assert!(e.id.starts_with("ext-"));
        assert!(e.enabled);
        let bad = json!({"name":"a","description":"","matches":["youtube.com"],"js":"x()","css":""});
        assert!(Extension::from_tool_input(&bad, "").is_err());
        let empty = json!({"name":"a","description":"","matches":["<all_urls>"],"js":" ","css":""});
        assert!(Extension::from_tool_input(&empty, "").is_err());
        let named = json!({"name":"Dark YouTube","description":"","matches":["<all_urls>"],"js":"","css":"a{}"});
        assert!(Extension::from_tool_input(&named, "").unwrap().id.starts_with("dark-youtube-"));
    }

    #[test]
    fn permissions_flag_risky_code_first() {
        let p = permissions(&ext(&["<all_urls>"], "fetch('https://x', {body: document.cookie})"));
        assert_eq!(p[0].level, Level::Danger);
        assert!(p.iter().any(|x| x.label.contains("인터넷")));
        assert!(p.iter().any(|x| x.label.contains("쿠키")));
        assert!(p.iter().any(|x| x.label == "모든 사이트에서 실행" && x.level == Level::Caution));
        let safe = permissions(&ext(&["*://*.youtube.com/*"], "document.querySelectorAll('a').forEach(a=>a.remove())"));
        assert!(safe.iter().all(|x| x.level == Level::Info));
        assert_eq!(safe[0].label, "실행할 사이트: youtube.com");
    }

    #[test]
    fn page_script_only_for_enabled_matching() {
        let mut a = ext(&["*://*.a.com/*"], "A()");
        let b = ext(&["*://*.b.com/*"], "B()");
        let js = page_script(&[a.clone(), b.clone()], "https://www.a.com/").unwrap();
        assert!(js.contains("A()") && !js.contains("B()"));
        assert!(js.contains("__eveExt_"));
        a.enabled = false;
        assert!(page_script(&[a, b], "https://www.a.com/").is_none());
    }

    #[test]
    fn save_and_load_round_trip() {
        let mut e = ext(&["<all_urls>"], "x()\n// 한글");
        e.css = "a{color:red}".into();
        e.enabled = false;
        let list = load_all(&save_all(std::slice::from_ref(&e)));
        assert_eq!(list, vec![e]);
        assert!(load_all("not json").is_empty());
    }
}
