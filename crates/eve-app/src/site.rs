//! 사이트별 꾸미기 (`docs/plan.md` 5장): 다크 모드로 보기, 복사·선택 막기 풀기, 사용자 CSS,
//! 그리고 광고 차단의 요소 숨기기를 하나의 스크립트로 묶어 페이지에 넣는다.
//!
//! - 페이지 머리를 읽었을 때와 다 불러왔을 때 두 번 넣는다 (나중에 생기는 요소·처리기도 잡도록).
//!   같은 `<style id="eve-site">`를 고쳐 쓰므로 여러 번 넣어도 겹치지 않는다
//! - 웹 페이지 다크 모드: 사이트에 다크 테마를 요청하고(`prefers-color-scheme: dark`), 그래도 밝은
//!   사이트는 다크 엔진(`dark.js`)이 실제 색을 읽어 짙은 회색·밝은 글자로 다시 칠한다 (색 뒤집기가 아님)

use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiteCfg {
    /// 다크 모드: None이면 전체 설정을 따르고, Some(true/false)이면 이 사이트만 항상 어둡게/밝게
    pub dark: Option<bool>,
    /// 복사·선택·오른쪽 클릭을 막는 처리를 무력화
    pub unlock: bool,
    /// 사용자 CSS
    pub css: String,
}

impl SiteCfg {
    pub fn is_empty(&self) -> bool {
        self.dark.is_none() && !self.unlock && self.css.trim().is_empty()
    }
}

/// 호스트 → 설정
pub type Sites = BTreeMap<String, SiteCfg>;

/// 다크 엔진 (페이지의 색을 읽어 다시 칠한다). 한 번 넣으면 `window.__eveDark.on()/off()`로 바로 켜고 끈다
pub const DARK_ENGINE_JS: &str = include_str!("dark.js");

/// 다크 모드를 켜거나 끄는 스크립트 (엔진이 없으면 함께 넣는다)
pub fn dark_js(on: bool) -> String {
    let call = if on { "window.__eveDark.on()" } else { "window.__eveDark.off()" };
    format!("{DARK_ENGINE_JS}\n;try{{{call}}}catch(e){{}}")
}

/// 이 사이트에서 다크 모드인가 (사이트 예외 > 전체 설정)
pub fn dark_for(global: bool, cfg: Option<&SiteCfg>) -> bool {
    cfg.and_then(|c| c.dark).unwrap_or(global)
}

pub const UNLOCK_CSS: &str = "*{user-select:text!important;-webkit-user-select:text!important}";

/// 페이지가 막아 둔 처리기보다 먼저(캡처 단계, window) 사건을 가로채 페이지 처리기가 실행되지 않게 한다
const UNLOCK_JS: &str = "if(!window.__eveUnlock){window.__eveUnlock=1;\
['contextmenu','selectstart','copy','cut','paste','dragstart','beforecopy'].forEach(function(t){\
window.addEventListener(t,function(e){e.stopImmediatePropagation();},true);});}\
['oncontextmenu','onselectstart','oncopy','oncut','onpaste','ondragstart'].forEach(function(p){\
try{document[p]=null;if(document.body){document.body[p]=null;}}catch(e){}});";

/// JS 문자열 글자로 (따옴표·역슬래시·줄바꿈·`</` 이스케이프)
pub fn js_string(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\u{2028}' => o.push_str("\\u2028"),
            '\u{2029}' => o.push_str("\\u2029"),
            '<' => o.push_str("\\u003c"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// 페이지에 넣을 스크립트. 넣을 것이 없으면 None
pub fn page_script(hide_css: Option<&str>, cfg: Option<&SiteCfg>) -> Option<String> {
    let mut css = String::new();
    if let Some(h) = hide_css {
        css.push_str(h);
        css.push('\n');
    }
    let mut js_extra = "";
    if let Some(c) = cfg {
        if c.unlock {
            css.push_str(UNLOCK_CSS);
            css.push('\n');
            js_extra = UNLOCK_JS;
        }
        if !c.css.trim().is_empty() {
            css.push_str(&c.css);
            css.push('\n');
        }
    }
    if css.is_empty() && js_extra.is_empty() {
        return None;
    }
    Some(format!(
        "(function(){{try{{var s=document.getElementById('eve-site');\
if(!s){{s=document.createElement('style');s.id='eve-site';(document.head||document.documentElement).appendChild(s);}}\
s.textContent={};{js_extra}}}catch(e){{}}}})()",
        js_string(&css)
    ))
}

/// 설정 파일 형식: `site.dark=호스트`(항상 어둡게), `site.light=호스트`(항상 밝게), `site.unlock=호스트`,
/// `site.css=호스트<탭>CSS(줄바꿈은 \n)`
pub fn to_lines(sites: &Sites) -> Vec<String> {
    let mut v = Vec::new();
    for (host, c) in sites {
        match c.dark {
            Some(true) => v.push(format!("site.dark={host}")),
            Some(false) => v.push(format!("site.light={host}")),
            None => {}
        }
        if c.unlock {
            v.push(format!("site.unlock={host}"));
        }
        if !c.css.trim().is_empty() {
            v.push(format!("site.css={host}\t{}", c.css.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "")));
        }
    }
    v
}

pub fn apply_line(sites: &mut Sites, key: &str, value: &str) -> bool {
    match key {
        "site.dark" | "site.light" | "site.unlock" => {
            let host = value.trim().to_ascii_lowercase();
            if host.is_empty() {
                return true;
            }
            let c = sites.entry(host).or_default();
            match key {
                "site.dark" => c.dark = Some(true),
                "site.light" => c.dark = Some(false),
                _ => c.unlock = true,
            }
        }
        "site.css" => {
            let (host, css) = value.split_once('\t').unwrap_or((value, ""));
            let host = host.trim().to_ascii_lowercase();
            if !host.is_empty() {
                let mut out = String::new();
                let mut it = css.chars();
                while let Some(c) = it.next() {
                    if c == '\\' {
                        match it.next() {
                            Some('n') => out.push('\n'),
                            Some(o) => out.push(o),
                            None => {}
                        }
                    } else {
                        out.push(c);
                    }
                }
                sites.entry(host).or_default().css = out;
            }
        }
        _ => return false,
    }
    true
}

/// 로그인 폼 감시: 비밀번호 칸이 있으면 알리고, 폼을 보내면 아이디·비밀번호를 콘솔 신호로 알린다.
/// 앱은 신호를 받은 웹뷰의 주소로 출처를 정한다 (페이지가 다른 출처를 사칭할 수 없다)
pub const LOGIN_WATCH_JS: &str = "(function(){if(window.__eveLogin)return;window.__eveLogin=1;\
var U='input[autocomplete=username],input[type=email],input[name*=user],input[name*=login],input[name*=email],input[id*=user],input[id*=email],input[type=text]';\
function scan(){if(document.querySelector('input[type=password]'))console.log('__eve_has_login__');}\
function grab(f){var pw=f.querySelector('input[type=password]');if(!pw||!pw.value)return;var u=f.querySelector(U);\
console.log('__eve_login__:'+encodeURIComponent(u?u.value:'')+'|'+encodeURIComponent(pw.value));}\
window.addEventListener('submit',function(e){if(e.target&&e.target.querySelector)grab(e.target);},true);\
window.addEventListener('click',function(e){var b=e.target&&e.target.closest&&e.target.closest('button,input[type=submit]');\
if(b&&b.form)grab(b.form);},true);\
window.addEventListener('keydown',function(e){if(e.key==='Enter'&&e.target&&e.target.form)grab(e.target.form);},true);\
var cur=null,bt=0;\
function kind(el){if(!el||el.tagName!=='INPUT')return '';var f=el.form||document;if(!f.querySelector('input[type=password]'))return '';\
var n=f.querySelectorAll('input[type=password]').length;var ac=(el.getAttribute('autocomplete')||'')+' '+((f.querySelector('input[type=password]')||{}).autocomplete||'');\
if(ac.indexOf('new-password')>=0||n>1)return el.type==='password'?'new':'';if(el.type==='password'||el.matches(U))return 'login';return '';}\
function tell(){if(!cur)return;var r=cur.getBoundingClientRect();if(r.width===0){return;}\
console.log('__eve_field__:'+kind(cur)+'|'+Math.round(r.left)+'|'+Math.round(r.top)+'|'+Math.round(r.width)+'|'+Math.round(r.height));}\
window.addEventListener('focusin',function(e){var k=kind(e.target);clearTimeout(bt);if(k){cur=e.target;tell();}},true);\
window.addEventListener('focusout',function(){bt=setTimeout(function(){if(cur){cur=null;console.log('__eve_field_blur__');}},150);},true);\
window.addEventListener('input',function(e){if(cur&&e.target===cur){cur=null;console.log('__eve_field_blur__');}},true);\
window.addEventListener('scroll',function(){if(cur)tell();},true);window.addEventListener('resize',function(){if(cur)tell();});\
if(document.readyState!=='loading')scan();else document.addEventListener('DOMContentLoaded',scan);setTimeout(scan,1500);})()";

/// 저장된 아이디·비밀번호를 비밀번호 칸이 있는 폼에 넣는다
pub fn fill_js(username: &str, password: &str) -> String {
    format!(
        "(function(u,p){{var pw=document.querySelector('input[type=password]');if(!pw)return;var f=pw.form||document;\
var x=f.querySelector('input[autocomplete=username],input[type=email],input[name*=user],input[name*=login],input[name*=email],input[id*=user],input[id*=email],input[type=text]');\
function s(el,v){{el.focus();el.value=v;el.dispatchEvent(new Event('input',{{bubbles:true}}));el.dispatchEvent(new Event('change',{{bubbles:true}}));}}\
if(x&&u)s(x,u);s(pw,p);}})({},{})",
        js_string(username),
        js_string(password)
    )
}

/// 새 비밀번호 칸(들)에 만든 비밀번호를 넣는다 (가입 폼의 "비밀번호 확인" 칸까지)
pub fn fill_new_password_js(password: &str) -> String {
    format!(
        "(function(p){{var a=document.activeElement;var f=(a&&a.form)||document;var l=f.querySelectorAll('input[type=password]');\
for(var i=0;i<l.length;i++){{var el=l[i];el.value=p;el.dispatchEvent(new Event('input',{{bubbles:true}}));\
el.dispatchEvent(new Event('change',{{bubbles:true}}));}}}})({})",
        js_string(password)
    )
}

/// 페이지가 보낸 로그인 신호
#[derive(Clone, Debug, PartialEq)]
pub enum LoginSignal {
    /// 비밀번호 칸이 있다
    HasForm,
    /// 폼을 보냈다 (아이디, 비밀번호)
    Submitted(String, String),
    /// 아이디·비밀번호 칸에 포커스: 종류와 칸의 자리 (페이지 좌표, CSS 픽셀)
    Field(FieldKind, [f32; 4]),
    /// 칸에서 포커스가 빠졌거나 글을 쓰기 시작함
    FieldBlur,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// 로그인 폼의 아이디·비밀번호 칸
    Login,
    /// 가입·비밀번호 바꾸기 폼의 새 비밀번호 칸
    NewPassword,
}

pub fn parse_login_signal(msg: &str) -> Option<LoginSignal> {
    let msg = msg.trim();
    if msg == "__eve_has_login__" {
        return Some(LoginSignal::HasForm);
    }
    if msg == "__eve_field_blur__" {
        return Some(LoginSignal::FieldBlur);
    }
    if let Some(rest) = msg.strip_prefix("__eve_field__:") {
        let p: Vec<&str> = rest.split('|').collect();
        let [k, x, y, w, h] = p[..] else { return None };
        let kind = match k {
            "login" => FieldKind::Login,
            "new" => FieldKind::NewPassword,
            _ => return None,
        };
        let n = |v: &str| v.parse::<f32>().ok().filter(|f| f.is_finite());
        return Some(LoginSignal::Field(kind, [n(x)?, n(y)?, n(w)?.max(0.0), n(h)?.max(0.0)]));
    }
    let rest = msg.strip_prefix("__eve_login__:")?;
    let (u, p) = rest.split_once('|')?;
    let (u, p) = (percent_decode(u)?, percent_decode(p)?);
    (!p.is_empty()).then_some(LoginSignal::Submitted(u, p))
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_signals() {
        assert_eq!(parse_login_signal("__eve_has_login__"), Some(LoginSignal::HasForm));
        assert_eq!(
            parse_login_signal("__eve_login__:me%40a.test|p%7Cw%20%ED%95%9C"),
            Some(LoginSignal::Submitted("me@a.test".into(), "p|w 한".into()))
        );
        assert_eq!(parse_login_signal("__eve_login__:me|"), None, "빈 비밀번호는 무시");
        assert_eq!(parse_login_signal("hello"), None);
        assert_eq!(parse_login_signal("__eve_login__:%zz|x"), None);
        assert_eq!(
            parse_login_signal("__eve_field__:login|10|20|300|32"),
            Some(LoginSignal::Field(FieldKind::Login, [10.0, 20.0, 300.0, 32.0]))
        );
        assert_eq!(
            parse_login_signal("__eve_field__:new|0|0|1|1")
                .map(|s| matches!(s, LoginSignal::Field(FieldKind::NewPassword, _))),
            Some(true)
        );
        assert_eq!(parse_login_signal("__eve_field__:other|0|0|1|1"), None);
        assert_eq!(parse_login_signal("__eve_field_blur__"), Some(LoginSignal::FieldBlur));
        assert!(fill_new_password_js("a\"b").contains("a\\\"b"));
        let js = fill_js("a\"b", "</script>");
        assert!(js.contains("\\u003c/script>") && js.contains("a\\\"b"));
    }

    #[test]
    fn dark_choice() {
        let on = SiteCfg { dark: Some(true), ..Default::default() };
        let off = SiteCfg { dark: Some(false), ..Default::default() };
        assert!(dark_for(true, None));
        assert!(!dark_for(false, None));
        assert!(dark_for(false, Some(&on)), "사이트 예외가 이긴다");
        assert!(!dark_for(true, Some(&off)));
        assert!(dark_js(true).contains("__eveDark.on()") && dark_js(false).contains("__eveDark.off()"));
    }

    #[test]
    fn js_strings_are_safe() {
        assert_eq!(js_string("a\"b\\c\n</style>"), "\"a\\\"b\\\\c\\n\\u003c/style>\"");
    }

    #[test]
    fn scripts() {
        assert_eq!(page_script(None, None), None);
        assert_eq!(page_script(None, Some(&SiteCfg::default())), None);
        let s = page_script(Some(".ad{display:none!important}"), None).unwrap();
        assert!(s.contains("eve-site") && s.contains(".ad{display:none") && !s.contains("__eveUnlock"));
        let cfg = SiteCfg { dark: Some(true), unlock: true, css: "body{font-size:20px}".into() };
        let s = page_script(None, Some(&cfg)).unwrap();
        assert!(s.contains("__eveUnlock") && s.contains("font-size:20px"));
    }

    #[test]
    fn settings_round_trip() {
        let mut sites = Sites::new();
        sites.insert("news.test".into(), SiteCfg { dark: Some(true), unlock: false, css: "a{color:red}\nb\\c".into() });
        sites.insert("shop.test".into(), SiteCfg { dark: Some(false), unlock: true, css: String::new() });
        sites.insert("x.test".into(), SiteCfg { dark: None, unlock: true, css: String::new() });
        let mut back = Sites::new();
        for l in to_lines(&sites) {
            let (k, v) = l.split_once('=').unwrap();
            assert!(apply_line(&mut back, k, v));
        }
        assert_eq!(back, sites);
        assert!(!apply_line(&mut back, "tab", "x"));
    }
}
