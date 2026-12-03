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
    /// 숨긴 요소의 CSS 선택자 (눌러서 고른 것·AI가 고른 것). [`SiteCfg::add_hide`]로만 넣는다
    pub hide: Vec<String>,
    /// 글꼴
    pub font: SiteFont,
    /// 색: 색상각을 이만큼 돌린다 (0이면 그대로, 1~359)
    pub hue: u16,
}

impl SiteCfg {
    pub fn is_empty(&self) -> bool {
        self.dark.is_none()
            && !self.unlock
            && self.css.trim().is_empty()
            && self.hide.is_empty()
            && self.font == SiteFont::Original
            && self.hue == 0
    }

    /// 숨길 선택자를 더한다. 검증에 걸리거나, 이미 있거나, 가득 찼으면 false
    pub fn add_hide(&mut self, sel: &str) -> bool {
        let sel = sel.trim();
        if !valid_selector(sel) || self.hide.len() >= MAX_HIDE || self.hide.iter().any(|h| h == sel) {
            return false;
        }
        self.hide.push(sel.to_string());
        true
    }
}

/// 사이트 글꼴
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SiteFont {
    /// 사이트가 정한 글꼴
    #[default]
    Original,
    /// 고딕 (OS 기본 산세리프)
    Sans,
    /// 명조
    Serif,
    /// 고정폭
    Mono,
}

impl SiteFont {
    pub const ALL: [SiteFont; 4] = [SiteFont::Original, SiteFont::Sans, SiteFont::Serif, SiteFont::Mono];

    pub fn key(self) -> &'static str {
        match self {
            SiteFont::Original => "original",
            SiteFont::Sans => "sans",
            SiteFont::Serif => "serif",
            SiteFont::Mono => "mono",
        }
    }

    /// 모르는 값은 `Original`
    pub fn from_key(k: &str) -> SiteFont {
        SiteFont::ALL.into_iter().find(|f| f.key() == k.trim()).unwrap_or_default()
    }

    fn family(self) -> Option<&'static str> {
        match self {
            SiteFont::Original => None,
            SiteFont::Sans => Some(
                "system-ui,-apple-system,\"Segoe UI\",\"Apple SD Gothic Neo\",\"Malgun Gothic\",\"Noto Sans KR\",sans-serif",
            ),
            SiteFont::Serif => {
                Some("\"Noto Serif KR\",\"Nanum Myeongjo\",AppleMyungjo,Batang,Georgia,\"Times New Roman\",serif")
            }
            SiteFont::Mono => Some("ui-monospace,\"SF Mono\",Menlo,Consolas,D2Coding,monospace"),
        }
    }
}

/// 사이트마다 숨길 수 있는 요소 수
pub const MAX_HIDE: usize = 100;

/// 숨길 선택자로 써도 되는가. 선택자는 페이지 JS·AI가 만들므로 믿지 않는다:
/// 규칙을 깨고 나올 수 있는 글자(`{ } < ;`·줄바꿈)와 페이지 전체를 가리는 것(`html`·`body`·`:root`·`*`)을 막는다
pub fn valid_selector(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && t.len() <= 200
        && !t.chars().any(|c| matches!(c, '{' | '}' | '<' | ';' | '\n' | '\r') || c.is_control())
        && !t.contains("/*")
        && !["html", "body", ":root", "*", "html body", "html > body"].contains(&t.to_ascii_lowercase().as_str())
}

/// 숨김·글꼴·색을 CSS로. 숨김은 선택자마다 규칙 하나 (하나가 잘못되어도 나머지는 산다)
pub fn boost_css(c: &SiteCfg) -> String {
    let mut css = String::new();
    for h in c.hide.iter().filter(|h| valid_selector(h)) {
        css.push_str(h);
        css.push_str("{display:none!important}\n");
    }
    if let Some(f) = c.font.family() {
        // 아이콘 글꼴·코드는 그대로 둔다
        css.push_str(
            "body,body *:not(i):not([class*=icon]):not([class*=Icon]):not([class*=fa-]):not(code):not(pre):not(kbd):not(samp)",
        );
        css.push_str(&format!("{{font-family:{f}!important}}\n"));
    }
    if (1..360).contains(&c.hue) {
        // 페이지 전체의 색상각을 돌리고, 사진·영상은 반대로 돌려 원래 색으로
        let h = c.hue;
        css.push_str(&format!(
            "html{{filter:hue-rotate({h}deg)!important}}\
img,video,picture,canvas,iframe,embed,object,[style*=\"background-image\"]{{filter:hue-rotate(-{h}deg)!important}}\n"
        ));
    }
    css
}

/// 호스트 → 설정
pub type Sites = BTreeMap<String, SiteCfg>;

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
        css.push_str(&boost_css(c));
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
        for h in &c.hide {
            v.push(format!("site.hide={host}\t{h}"));
        }
        if c.font != SiteFont::Original {
            v.push(format!("site.font={host}\t{}", c.font.key()));
        }
        if (1..360).contains(&c.hue) {
            v.push(format!("site.hue={host}\t{}", c.hue));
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
        "site.hide" | "site.font" | "site.hue" => {
            let (host, v) = value.split_once('\t').unwrap_or((value, ""));
            let host = host.trim().to_ascii_lowercase();
            if host.is_empty() {
                return true;
            }
            // 잘못된 값은 버린다 (빈 설정을 만들지 않는다)
            match key {
                "site.hide" if valid_selector(v) => {
                    sites.entry(host).or_default().add_hide(v);
                }
                "site.font" if SiteFont::from_key(v) != SiteFont::Original => {
                    sites.entry(host).or_default().font = SiteFont::from_key(v);
                }
                "site.hue" => {
                    if let Ok(h) = v.trim().parse::<u16>()
                        && (1..360).contains(&h)
                    {
                        sites.entry(host).or_default().hue = h;
                    }
                }
                _ => {}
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

pub(crate) fn percent_decode(s: &str) -> Option<String> {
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

/// 요소의 선택자를 만드는 JS 함수들 (`sel(el)`): 좋은 id, 아니면 태그·class·순서로 5단계까지 올라가며 하나만 맞을 때까지
macro_rules! sel_js {
    () => {
        r#"function good(c){return /^[A-Za-z_][\w-]{0,40}$/.test(c)&&!/\d{3}/.test(c)&&!/^(is-|has-)?(active|hover|focus|focused|open|selected|visible|show|hidden|current)$/.test(c);}
function one(s){try{return document.querySelectorAll(s).length===1;}catch(e){return false;}}
function part(el){var t=el.tagName.toLowerCase();var s=t+Array.prototype.filter.call(el.classList,good).slice(0,2).map(function(c){return '.'+c;}).join('');
var p=el.parentElement;if(p){var same=Array.prototype.filter.call(p.children,function(x){return x.tagName===el.tagName;});if(same.length>1)s+=':nth-of-type('+(same.indexOf(el)+1)+')';}return s;}
function sel(el){if(el.id&&good(el.id)&&one('#'+el.id))return '#'+el.id;var path=[];var e=el;
for(var i=0;i<5&&e&&e!==document.body&&e!==document.documentElement;i++){path.unshift(part(e));var s=path.join(' > ');if(one(s)&&(path.length>1||/[.#]/.test(s)))return s;
var up=e.parentElement;if(up&&up.id&&good(up.id)&&one('#'+up.id+' > '+s))return '#'+up.id+' > '+s;e=up;}return path.join(' > ');}
"#
    };
}

/// 요소 고르기: 마우스 아래 요소를 테두리로 보이고, 누르면 숨기고 선택자를 콘솔로 알린다
/// (`__eve_zap__:<선택자>`). 고르는 동안 페이지의 클릭은 캡처 단계에서 막는다. Esc는 끝 (`__eve_zap_end__`)
pub const ZAP_JS: &str = concat!(
    r#"(function(){if(window.__eveZap)return;
var box=document.createElement('div');
box.style.cssText='position:fixed;pointer-events:none;z-index:2147483647;border:2px solid #4f8cff;background:rgba(79,140,255,.18);border-radius:3px;display:none;box-sizing:border-box';
document.documentElement.appendChild(box);
"#,
    sel_js!(),
    r#"function target(e){var el=e.target;return el&&el.nodeType===1&&el!==document.body&&el!==document.documentElement?el:null;}
function move(e){var el=target(e);if(!el){box.style.display='none';return;}var r=el.getBoundingClientRect();
box.style.display='block';box.style.left=r.left+'px';box.style.top=r.top+'px';box.style.width=r.width+'px';box.style.height=r.height+'px';}
function block(e){e.preventDefault();e.stopImmediatePropagation();}
function click(e){block(e);var el=target(e);if(!el)return;var s=sel(el);el.style.setProperty('display','none','important');box.style.display='none';console.log('__eve_zap__:'+s);}
function key(e){if(e.key==='Escape'){block(e);stop();console.log('__eve_zap_end__');}}
var evs=['mousedown','mouseup','pointerdown','pointerup','auxclick','dblclick','contextmenu','submit'];
function stop(){window.removeEventListener('mousemove',move,true);window.removeEventListener('click',click,true);window.removeEventListener('keydown',key,true);
evs.forEach(function(n){window.removeEventListener(n,block,true);});box.remove();window.__eveZap=null;}
window.addEventListener('mousemove',move,true);window.addEventListener('click',click,true);window.addEventListener('keydown',key,true);
evs.forEach(function(n){window.addEventListener(n,block,true);});window.__eveZap={stop:stop};})()"#
);

/// AI 정리에 보낼 페이지 구조 요약의 최대 줄 수
pub const MAX_OUTLINE: usize = 300;

/// 페이지 구조 요약: 보이는 큰 요소마다 `선택자 | 역할 | 너비x높이 | 짧은 글` 한 줄 (들여쓰기가 깊이).
/// 입력칸·글상자·고르기 상자는 건너뛰고 그 값은 읽지 않는다. 편집 가능한 영역의 글도 보내지 않는다
pub const OUTLINE_JS: &str = concat!(
    "(function(){",
    sel_js!(),
    r#"var out=[],max=300,seen=0;
var skip={SCRIPT:1,STYLE:1,NOSCRIPT:1,TEMPLATE:1,svg:1,SVG:1,INPUT:1,TEXTAREA:1,SELECT:1,OPTION:1,BR:1,HR:1,LINK:1,META:1};
function txt(el){if(el.isContentEditable)return '';var t='';for(var n=el.firstChild;n;n=n.nextSibling){if(n.nodeType===3)t+=n.nodeValue;}
return t.replace(/\s+/g,' ').trim().slice(0,40);}
function walk(el,d){if(out.length>=max||seen>6000||d>12||skip[el.tagName])return;seen++;
var cs=getComputedStyle(el);if(cs.display==='none'||cs.visibility==='hidden')return;
var r=el.getBoundingClientRect();var big=r.width>=40&&r.height>=16;
if(big){var role=el.getAttribute('role')||(cs.position==='fixed'||cs.position==='sticky'?cs.position:'');
out.push(new Array(d+1).join('  ')+sel(el)+' | '+role+' | '+Math.round(r.width)+'x'+Math.round(r.height)+' | '+txt(el));}
for(var c=el.firstElementChild;c;c=c.nextElementSibling)walk(c,big?d+1:d);}
if(document.body)for(var c=document.body.firstElementChild;c;c=c.nextElementSibling)walk(c,0);
return out.join('\n');})()"#
);

/// 요소 고르기를 끝낸다 (고르는 중이 아니면 아무 일도 없다)
pub const ZAP_STOP_JS: &str = "window.__eveZap&&window.__eveZap.stop()";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZapSignal {
    /// 요소 하나를 골랐다 (검증한 선택자)
    Pick(String),
    /// 페이지에서 Esc
    End,
}

/// 요소 고르기 콘솔 신호. 선택자는 검증한다 (페이지가 보낸 글은 믿지 않는다)
pub fn parse_zap(msg: &str) -> Option<ZapSignal> {
    if msg == "__eve_zap_end__" {
        return Some(ZapSignal::End);
    }
    let sel = msg.strip_prefix("__eve_zap__:")?.trim();
    valid_selector(sel).then(|| ZapSignal::Pick(sel.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zap_signals() {
        assert_eq!(parse_zap("__eve_zap__:div.ad > p"), Some(ZapSignal::Pick("div.ad > p".into())));
        assert_eq!(parse_zap("__eve_zap__:body"), None, "검증에 걸리면 무시");
        assert_eq!(parse_zap("__eve_zap_end__"), Some(ZapSignal::End));
        assert_eq!(parse_zap("hello"), None);
        // 고르는 동안 페이지는 클릭을 받지 않고, Esc로 끝낼 수 있다
        for part in [
            "addEventListener('click'",
            ",true)",
            "stopImmediatePropagation",
            "preventDefault",
            "Escape",
            "__eve_zap_end__",
            "__eve_zap__:",
        ] {
            assert!(ZAP_JS.contains(part), "{part}");
        }
        assert!(ZAP_STOP_JS.contains("__eveZap"));
        assert!(ZAP_JS.contains("path.length>1"), "맨 태그 하나(`a`)만인 선택자는 쓰지 않는다");
    }

    #[test]
    fn selectors_are_checked() {
        for ok in ["#ad", ".sidebar > .promo", "div.banner:nth-of-type(2)", "aside[role=complementary]", "#a\\:b"] {
            assert!(valid_selector(ok), "{ok}");
        }
        for bad in
            ["", "body", " html ", ":root", "*", "a{}", "a;b", "<b>", "a\nb", &"a".repeat(201), "}body{display:none"]
        {
            assert!(!valid_selector(bad), "{bad:?}");
        }
    }

    #[test]
    fn hide_list_dedups_and_caps() {
        let mut c = SiteCfg::default();
        assert!(c.add_hide(" #ad "));
        assert!(!c.add_hide("#ad"), "같은 것");
        assert!(!c.add_hide("body"), "검증");
        assert_eq!(c.hide, ["#ad"]);
        for i in 0..200 {
            c.add_hide(&format!(".x{i}"));
        }
        assert_eq!(c.hide.len(), MAX_HIDE);
        assert!(!c.is_empty());
    }

    #[test]
    fn boost_css_covers_hide_font_and_hue() {
        let mut c = SiteCfg::default();
        assert_eq!(boost_css(&c), "");
        assert!(c.is_empty());
        c.add_hide("#ad");
        c.add_hide(".promo");
        let css = boost_css(&c);
        assert!(css.contains("#ad{display:none!important}") && css.contains(".promo{display:none!important}"), "{css}");
        c.font = SiteFont::Serif;
        assert!(boost_css(&c).contains("font-family:"));
        assert!(boost_css(&c).contains("serif"));
        c.hue = 120;
        let css = boost_css(&c);
        assert!(css.contains("hue-rotate(120deg)") && css.contains("hue-rotate(-120deg)"), "{css}");
        assert!(page_script(None, Some(&c)).is_some_and(|js| js.contains("display:none")));
        for f in [SiteFont::Original, SiteFont::Sans, SiteFont::Serif, SiteFont::Mono] {
            assert_eq!(SiteFont::from_key(f.key()), f);
        }
    }

    #[test]
    fn boosts_round_trip_through_lines() {
        let mut sites = Sites::new();
        let mut c = SiteCfg { font: SiteFont::Mono, hue: 200, ..Default::default() };
        c.add_hide("div.a > p:nth-of-type(2)");
        c.add_hide("#b");
        sites.insert("news.test".into(), c);
        let mut back = Sites::new();
        for l in to_lines(&sites) {
            let (k, v) = l.split_once('=').unwrap();
            assert!(apply_line(&mut back, k, v), "{l}");
        }
        assert_eq!(back, sites);
        // 잘못된 줄은 무시한다
        let mut s = Sites::new();
        apply_line(&mut s, "site.hide", "x.test\tbody");
        apply_line(&mut s, "site.hue", "x.test\t999");
        apply_line(&mut s, "site.font", "x.test\tcomic");
        assert!(s.get("x.test").is_none_or(SiteCfg::is_empty), "{s:?}");
    }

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
        let cfg = SiteCfg { dark: Some(true), unlock: true, css: "body{font-size:20px}".into(), ..Default::default() };
        let s = page_script(None, Some(&cfg)).unwrap();
        assert!(s.contains("__eveUnlock") && s.contains("font-size:20px"));
    }

    #[test]
    fn settings_round_trip() {
        let mut sites = Sites::new();
        sites.insert(
            "news.test".into(),
            SiteCfg { dark: Some(true), unlock: false, css: "a{color:red}\nb\\c".into(), ..Default::default() },
        );
        sites.insert(
            "shop.test".into(),
            SiteCfg { dark: Some(false), unlock: true, css: String::new(), ..Default::default() },
        );
        sites.insert("x.test".into(), SiteCfg { dark: None, unlock: true, css: String::new(), ..Default::default() });
        let mut back = Sites::new();
        for l in to_lines(&sites) {
            let (k, v) = l.split_once('=').unwrap();
            assert!(apply_line(&mut back, k, v));
        }
        assert_eq!(back, sites);
        assert!(!apply_line(&mut back, "tab", "x"));
    }

    #[test]
    fn outline_sends_structure_not_input_values() {
        assert!(OUTLINE_JS.contains("getBoundingClientRect"));
        assert!(!OUTLINE_JS.contains(".value"), "입력칸 값은 읽지 않는다");
        for skip in ["INPUT", "TEXTAREA", "SELECT", "SCRIPT", "STYLE"] {
            assert!(OUTLINE_JS.contains(skip), "{skip}는 건너뛴다");
        }
        assert!(OUTLINE_JS.contains(&MAX_OUTLINE.to_string()), "줄 수 제한");
    }
}
