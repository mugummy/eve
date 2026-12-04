//! 읽기 도구: 읽기 모드 (설계 18).
//!
//! 페이지에 넣는 JS가 본문을 골라 허락한 태그·속성만 새 요소로 옮겨 페이지 위 덮개(`#eve-reader`, Shadow DOM)에 그린다.
//! 덮개의 버튼은 콘솔 신호(`__eve_read__:…`)로 앱에 알린다. 다른 기능(요약·소리 내어 읽기)은 `window.__eveReader`를 쓴다.

/// 읽기 모드 켜기/끄기. 본문이 없으면 `__eve_read__:none`
pub const READER_JS: &str = r#"(function(){
var old=document.getElementById('eve-reader');if(old&&window.__eveReader){window.__eveReader.close();return;}
function plen(el){var n=0;el.querySelectorAll('p').forEach(function(p){n+=p.textContent.trim().length;});return n;}
var cand=document.querySelector('article')||document.querySelector('[role=main]')||document.querySelector('main');
if(!cand||plen(cand)<200){var m=new Map(),best=null,bs=0;
document.querySelectorAll('p').forEach(function(p){var t=p.textContent.trim().length;if(t<40)return;var a=p.parentElement;if(!a)return;
m.set(a,(m.get(a)||0)+t);if(a.parentElement)m.set(a.parentElement,(m.get(a.parentElement)||0)+t/2);});
m.forEach(function(v,k){if(v>bs){bs=v;best=k;}});cand=best&&plen(best)>=200?best:(cand&&plen(cand)>=200?cand:null);}
if(!cand){console.log('__eve_read__:none');return;}
var keep={P:'p',H1:'h1',H2:'h2',H3:'h3',H4:'h4',H5:'h5',H6:'h6',UL:'ul',OL:'ol',LI:'li',BLOCKQUOTE:'blockquote',PRE:'pre',CODE:'code',
FIGURE:'figure',FIGCAPTION:'figcaption',IMG:'img',A:'a',EM:'em',STRONG:'strong',B:'b',I:'i',BR:'br',HR:'hr',TABLE:'table',THEAD:'thead',
TBODY:'tbody',TR:'tr',TD:'td',TH:'th',SUP:'sup',SUB:'sub',DL:'dl',DT:'dt',DD:'dd',MARK:'mark',SMALL:'small',SPAN:'span'};
var drop={SCRIPT:1,STYLE:1,NOSCRIPT:1,IFRAME:1,OBJECT:1,EMBED:1,FORM:1,INPUT:1,BUTTON:1,SELECT:1,TEXTAREA:1,NAV:1,ASIDE:1,FOOTER:1,
SVG:1,CANVAS:1,VIDEO:1,AUDIO:1,LINK:1,META:1,TEMPLATE:1,DIALOG:1};
var junk=/(^|[-_\s])(ad|ads|advert|advertisement|promo|sponsor|sponsored|share|social|related|recommend|newsletter|banner|popup|comments?)([-_\s]|$)/i;
function web(u){try{var x=new URL(u,location.href);return (x.protocol==='https:'||x.protocol==='http:')?x.href:'';}catch(e){return '';}}
function clean(src){
if(src.nodeType===3)return document.createTextNode(src.nodeValue);
if(src.nodeType!==1)return null;var t=src.tagName.toUpperCase();if(drop[t])return null;
if(junk.test((typeof src.className==='string'?src.className:'')+' '+(src.id||'')))return null;
var cs=getComputedStyle(src);if(cs.display==='none'||cs.visibility==='hidden')return null;
var out=document.createElement(keep[t]||'div');
if(t==='A'){var h=web(src.getAttribute('href')||'');if(h)out.setAttribute('href',h);}
if(t==='IMG'){var s=web(src.currentSrc||src.getAttribute('src')||'');if(!s||(src.naturalWidth&&src.naturalWidth<60))return null;
out.setAttribute('src',s);out.setAttribute('alt',src.getAttribute('alt')||'');return out;}
if(t==='BR'||t==='HR')return out;
for(var c=src.firstChild;c;c=c.nextSibling){var k=clean(c);if(k)out.appendChild(k);}
if(!out.textContent.trim()&&!out.querySelector('img'))return null;return out;}
var body=clean(cand);if(!body){console.log('__eve_read__:none');return;}
var host=document.createElement('div');host.id='eve-reader';
host.style.cssText='position:fixed;inset:0;z-index:2147483646;';
var root=host.attachShadow({mode:'open'});
var dark=window.matchMedia&&matchMedia('(prefers-color-scheme: dark)').matches;
var st=document.createElement('style');
st.textContent=':host{all:initial}.wrap{position:absolute;inset:0;overflow:auto;background:'+(dark?'#16171c':'#fbfaf7')+';color:'+(dark?'#e4e4ea':'#1f1f24')+
';font:var(--size,19px)/1.75 -apple-system,"Segoe UI","Noto Sans KR","Malgun Gothic",sans-serif}'+
'.bar{position:sticky;top:0;display:flex;gap:6px;justify-content:center;flex-wrap:wrap;padding:10px 12px;background:'+(dark?'rgba(22,23,28,.92)':'rgba(251,250,247,.92)')+
';border-bottom:1px solid '+(dark?'#2a2b33':'#e6e3dc')+';z-index:1}'+
'button{font:13px -apple-system,"Segoe UI","Noto Sans KR",sans-serif;padding:6px 12px;border-radius:14px;border:0;cursor:pointer;background:'+(dark?'#2a2b33':'#ece9e2')+';color:inherit}'+
'button:hover{filter:brightness(1.08)}button.close{background:#4f8cff;color:#fff}'+
'.doc{max-width:680px;margin:0 auto;padding:32px 20px 120px}.site{font-size:13px;opacity:.6;margin-bottom:6px}'+
'.sum{display:none;margin:0 0 24px;padding:14px 18px;border-radius:12px;font-size:.9em;background:'+(dark?'#20222b':'#f0ede6')+'}.sum.on{display:block}'+
'.sum ul{margin:6px 0 0;padding-left:20px}img{max-width:100%;height:auto;border-radius:8px}a[href]{color:#4f8cff}'+
'pre{overflow:auto;padding:12px;border-radius:8px;background:'+(dark?'#20222b':'#f0ede6')+';font-size:.85em}'+
'blockquote{margin:1em 0;padding-left:16px;border-left:3px solid #4f8cff;opacity:.85}h1{font-size:1.8em;line-height:1.3}'+
'table{border-collapse:collapse}td,th{border:1px solid '+(dark?'#2a2b33':'#e6e3dc')+';padding:4px 8px}.speaking{background:rgba(79,140,255,.16);border-radius:6px}';
root.appendChild(st);
var wrap=document.createElement('div');wrap.className='wrap';root.appendChild(wrap);
var bar=document.createElement('div');bar.className='bar';wrap.appendChild(bar);
function btn(text,f,cls){var b=document.createElement('button');b.textContent=text;if(cls)b.className=cls;b.addEventListener('click',f);bar.appendChild(b);return b;}
var size=19;
btn('AI 요약',function(){console.log('__eve_read__:summary');});
var speak=btn('소리 내어 읽기',function(){console.log('__eve_read__:speak');});
btn('가−',function(){size=Math.max(14,size-1);wrap.style.setProperty('--size',size+'px');});
btn('가+',function(){size=Math.min(28,size+1);wrap.style.setProperty('--size',size+'px');});
btn('닫기 (Esc)',function(){close();},'close');
var doc=document.createElement('div');doc.className='doc';wrap.appendChild(doc);
var site=document.createElement('div');site.className='site';site.textContent=location.hostname;doc.appendChild(site);
if(!body.querySelector('h1')){var h=document.createElement('h1');h.textContent=document.title;doc.appendChild(h);}
var sum=document.createElement('div');sum.className='sum';doc.appendChild(sum);
doc.appendChild(body);
var overflow=document.documentElement.style.overflow;document.documentElement.style.overflow='hidden';
function key(e){if(e.key==='Escape'){e.preventDefault();e.stopImmediatePropagation();close();}}
window.addEventListener('keydown',key,true);
function close(){window.removeEventListener('keydown',key,true);host.remove();document.documentElement.style.overflow=overflow;
window.__eveReader=null;console.log('__eve_read__:close');}
window.__eveReader={close:close,body:body,wrap:wrap,speakButton:speak,
summary:function(title,points){sum.textContent='';var b=document.createElement('b');b.textContent=title;sum.appendChild(b);
if(points&&points.length){var ul=document.createElement('ul');points.forEach(function(p){var li=document.createElement('li');li.textContent=p;ul.appendChild(li);});sum.appendChild(ul);}
sum.className='sum on';}};
(document.body||document.documentElement).appendChild(host);wrap.focus&&wrap.focus();
console.log('__eve_read__:open');})()"#;

/// 소리 내어 읽기: 읽기 모드면 본문, 아니면 고른 글, 그것도 없으면 페이지 문단을 문단마다 읽고 읽는 문단을 칠한다.
/// 끝나면 `__eve_read__:speakend`, 음성이 없거나 3초 안에 시작하지 않으면 `__eve_read__:novoice`
pub const SPEAK_JS: &str = r#"(function(){var ss=window.speechSynthesis;
if(!ss||!window.SpeechSynthesisUtterance){console.log('__eve_read__:novoice');return;}
speechSynthesis.cancel();var R=window.__eveReader,blocks;
if(R){blocks=[].slice.call(R.body.querySelectorAll('h1,h2,h3,h4,p,li,blockquote,figcaption'));}
else{var sel=String(window.getSelection()||'').trim();
if(sel){blocks=[{textContent:sel}];}else{blocks=[].slice.call(document.querySelectorAll('article p,main p'));
if(!blocks.length)blocks=[].slice.call(document.querySelectorAll('p'));}}
blocks=blocks.filter(function(b){return b.textContent.trim().length>1&&!blocks.some(function(o){return o!==b&&b.contains&&b.contains(o);});});
var token={};window.__eveSpeak=token;var i=0,cur=null,started=false;
var lang=document.documentElement.lang||navigator.language;
function mark(b,on){if(b&&b.classList)b.classList.toggle('speaking',on);}
function done(){mark(cur,false);if(window.__eveSpeak===token){window.__eveSpeak=null;
if(R&&R.speakButton)R.speakButton.textContent='소리 내어 읽기';console.log('__eve_read__:speakend');}}
function next(){mark(cur,false);if(i>=blocks.length||window.__eveSpeak!==token){done();return;}
cur=blocks[i++];mark(cur,true);if(cur.scrollIntoView)cur.scrollIntoView({block:'center',behavior:'smooth'});
var u=new SpeechSynthesisUtterance(cur.textContent.trim().slice(0,4000));u.lang=lang;
u.onstart=function(){started=true;};u.onend=next;
u.onerror=function(e){if(e.error==='interrupted'||e.error==='canceled')return;
if(/unavailable|not-allowed/.test(e.error)){console.log('__eve_read__:novoice');window.__eveSpeak=token;done();return;}next();};
ss.speak(u);}
if(!blocks.length){done();return;}
if(R&&R.speakButton)R.speakButton.textContent='멈추기';
setTimeout(function(){if(!started&&window.__eveSpeak===token){ss.cancel();console.log('__eve_read__:novoice');done();}},3000);
next();})()"#;

/// 소리 내어 읽기를 멈춘다
pub const SPEAK_STOP_JS: &str = "(function(){window.__eveSpeak=null;window.speechSynthesis&&speechSynthesis.cancel();\
var R=window.__eveReader;if(R){if(R.speakButton)R.speakButton.textContent='소리 내어 읽기';\
[].forEach.call(R.body.querySelectorAll('.speaking'),function(b){b.classList.remove('speaking');});}})()";

/// 읽기 모드의 본문 글 (덮개가 없으면 빈 글)
pub const ARTICLE_TEXT_JS: &str = "window.__eveReader?window.__eveReader.body.innerText:''";

/// AI에 보낼 본문 최대 글자 수
pub const MAX_ARTICLE: usize = 12_000;

/// AI에 보낼 본문: 앞에서부터 [`MAX_ARTICLE`]자
pub fn article_for_ai(text: &str) -> String {
    text.trim().chars().take(MAX_ARTICLE).collect()
}

/// 읽기 모드 맨 위 요약 상자에 넣는다 (글은 JS 문자열로 넘기고, 덮개는 `textContent`로 넣는다)
pub fn summary_js(title: &str, points: &[String]) -> String {
    let list: Vec<String> = points.iter().map(|p| crate::site::js_string(p)).collect();
    format!("window.__eveReader&&window.__eveReader.summary({},[{}])", crate::site::js_string(title), list.join(","))
}

/// AI를 부르기 전에 막을 까닭 (AI 금지 사이트·연결 없음)
pub fn ai_block(site_blocked: bool, configured: bool) -> Option<&'static str> {
    if site_blocked {
        Some("AI를 쓰지 않을 사이트입니다 (AI 권한 설정)")
    } else if !configured {
        Some("먼저 AI를 연결해 주세요")
    } else {
        None
    }
}

/// 읽기 모드 신호
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadSignal {
    /// 본문을 찾지 못했다
    None,
    Open,
    Close,
    /// 덮개의 "AI 요약"
    Summary,
    /// 덮개의 "소리 내어 읽기" (읽는 중이면 멈추기)
    Speak,
    /// 다 읽었다 (또는 멈췄다)
    SpeakEnd,
    /// 쓸 수 있는 음성이 없다
    NoVoice,
}

pub fn parse_read(msg: &str) -> Option<ReadSignal> {
    Some(match msg.strip_prefix("__eve_read__:")? {
        "none" => ReadSignal::None,
        "open" => ReadSignal::Open,
        "close" => ReadSignal::Close,
        "summary" => ReadSignal::Summary,
        "speak" => ReadSignal::Speak,
        "speakend" => ReadSignal::SpeakEnd,
        "novoice" => ReadSignal::NoVoice,
        _ => return None,
    })
}

/// 고른 글로 할 일 (글자 고르기 칩)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickAct {
    Search,
    Translate,
    Ask,
    /// 고른 글을 메모에
    Note,
}

/// 칩이 보내는 글의 최대 길이 (글자)
pub const MAX_PICK: usize = 2_000;

/// 글자를 고르면 아래에 "검색 · 번역 · AI에게 · 메모" 칩을 띄운다 (Shadow DOM).
/// 입력칸·편집 영역 안의 선택에는 뜨지 않는다. 스크롤·다른 곳 클릭·Esc면 사라진다.
/// `window.__evePick.off()`로 끈다 (설정)
pub const PICK_JS: &str = concat!(
    "(function(){if(window.__evePick){window.__evePick.on();return;}",
    "var host=null,last='',off=false;",
    "function hide(){if(host){host.remove();host=null;}}",
    "function field(n){for(;n;n=n.parentNode||n.host){if(n.nodeType===1){var t=n.tagName;",
    "if(t==='INPUT'||t==='TEXTAREA'||t==='SELECT'||n.isContentEditable)return true;}}return false;}",
    "function send(a){var t=last.slice(0,2000);hide();var s=getSelection();s&&s.removeAllRanges();",
    "console.log('__eve_pick__:'+a+':'+encodeURIComponent(t));}",
    "function show(r){hide();host=document.createElement('div');host.id='eve-pick';",
    "host.style.cssText='all:initial;position:fixed;z-index:2147483647;left:0;top:0';",
    "var root=host.attachShadow({mode:'closed'});",
    "var st=document.createElement('style');st.textContent=",
    "'.c{display:flex;align-items:center;gap:2px;padding:3px;border-radius:10px;background:#fff;color:#1d1d22;",
    "font:500 13px/1 system-ui,sans-serif;box-shadow:0 4px 16px rgba(0,0,0,.18),0 0 0 1px rgba(0,0,0,.08)}",
    "button{all:unset;cursor:pointer;padding:7px 10px;border-radius:7px}",
    "button:hover,button:focus-visible{background:rgba(90,110,200,.16)}",
    ".d{opacity:.35}",
    "@media (prefers-color-scheme:dark){.c{background:#2a2a31;color:#eceef4;",
    "box-shadow:0 4px 16px rgba(0,0,0,.5),0 0 0 1px rgba(255,255,255,.1)}}';",
    "root.appendChild(st);var c=document.createElement('div');c.className='c';",
    "[['search','검색'],['translate','번역'],['ask','AI에게'],['note','메모']].forEach(function(b,i){",
    "if(i){var d=document.createElement('span');d.className='d';d.textContent='·';c.appendChild(d);}",
    "var e=document.createElement('button');e.textContent=b[1];",
    "e.addEventListener('mousedown',function(ev){ev.preventDefault();ev.stopPropagation();});",
    "e.addEventListener('click',function(ev){ev.stopPropagation();send(b[0]);});c.appendChild(e);});",
    "root.appendChild(c);document.documentElement.appendChild(host);",
    "var w=c.offsetWidth,h=c.offsetHeight,W=innerWidth,H=innerHeight;",
    "var x=Math.max(8,Math.min(r.left,W-w-8)),y=r.bottom+8;",
    "if(y+h>H-8)y=r.top-h-8;y=Math.max(8,Math.min(y,H-h-8));",
    "host.style.left=x+'px';host.style.top=y+'px';}",
    "document.addEventListener('mousedown',function(e){if(host&&e.composedPath().indexOf(host)<0)hide();},true);",
    "document.addEventListener('mouseup',function(e){if(off||e.button!==0)return;",
    "if(host&&e.composedPath().indexOf(host)>=0)return;",
    "setTimeout(function(){var s=getSelection();",
    "if(!s||s.isCollapsed||!s.rangeCount){hide();return;}",
    "var t=s.toString().trim(),a=document.activeElement;",
    "if(!t||field(s.anchorNode)||field(s.focusNode)||(a&&a!==document.body&&field(a))){hide();return;}",
    "var r=s.getRangeAt(0).getBoundingClientRect();if(!r.width&&!r.height){hide();return;}",
    "last=t;show(r);},0);},true);",
    "addEventListener('scroll',hide,true);",
    "document.addEventListener('keydown',function(e){if(e.key==='Escape')hide();},true);",
    "window.__evePick={off:function(){off=true;hide();},on:function(){off=false;}};})()"
);

/// 칩 끄기 (설정에서 껐을 때 열린 페이지들)
pub const PICK_OFF_JS: &str = "window.__evePick&&window.__evePick.off()";

/// `__eve_pick__:<동작>:<글>` → (동작, 글). 글은 디코드하고 `MAX_PICK`자로 자른다. 빈 글·모르는 동작은 None
pub fn parse_pick(msg: &str) -> Option<(PickAct, String)> {
    let rest = msg.strip_prefix("__eve_pick__:")?;
    let (act_s, text) = rest.split_once(':')?;
    let act = match act_s {
        "search" => PickAct::Search,
        "translate" => PickAct::Translate,
        "ask" => PickAct::Ask,
        "note" => PickAct::Note,
        _ => return None,
    };
    // 페이지가 보낸 글이니 너무 길면 디코드하지 않는다 (한 글자는 %XX 최대 4개)
    if text.len() > MAX_PICK * 12 {
        let cut = text.char_indices().nth(MAX_PICK).map_or(text.len(), |(i, _)| i);
        if text[..cut].contains('%') {
            return None;
        }
        return parse_pick(&format!("__eve_pick__:{act_s}:{}", &text[..cut]));
    }
    let text = crate::site::percent_decode(text)?;
    let text: String = text.trim().chars().take(MAX_PICK).collect();
    (!text.trim().is_empty()).then(|| (act, text.trim().to_string()))
}

/// 한 번에 번역할 글 마디 최대 수
pub const MAX_PIECES: usize = 200;
/// 한 번에 번역할 글의 최대 글자 수 (모두 더해서)
pub const MAX_TRANSLATE: usize = 8_000;

/// 번역할 글 마디를 모은다 (읽기 모드면 덮개 본문, 아니면 페이지). 아직 번역하지 않은 보이는 마디만,
/// 위에서부터 200개·8,000자까지. 마디는 `window.__eveTr.pending`에 두고 글의 JSON 배열을 돌려준다.
/// 스크립트·스타일·입력칸·편집 영역·코드는 건너뛴다
pub const COLLECT_TEXT_JS: &str = concat!(
    "(function(){var W=window.__eveTr||(window.__eveTr={seen:new WeakMap(),done:[]});",
    "var R=window.__eveReader,root=R?R.body:document.body;if(!root)return '[]';",
    "var skip={SCRIPT:1,STYLE:1,NOSCRIPT:1,TEXTAREA:1,INPUT:1,SELECT:1,OPTION:1,CODE:1,PRE:1,KBD:1,SAMP:1,SVG:1,MATH:1};",
    "var out=[],nodes=[],total=0;",
    "var tw=document.createTreeWalker(root,NodeFilter.SHOW_TEXT,{acceptNode:function(n){",
    "var t=n.nodeValue.trim();if(t.length<2||!/[^\\s\\d\\p{P}\\p{S}]/u.test(t)||W.seen.has(n))return NodeFilter.FILTER_REJECT;",
    "for(var e=n.parentElement;e&&e!==root.parentNode;e=e.parentElement){",
    "if(skip[e.tagName.toUpperCase()]||e.isContentEditable||e.id==='eve-pick')return NodeFilter.FILTER_REJECT;}",
    "var p=n.parentElement;if(!p||!p.getClientRects().length)return NodeFilter.FILTER_REJECT;",
    "var cs=getComputedStyle(p);if(cs.visibility==='hidden'||cs.display==='none')return NodeFilter.FILTER_REJECT;",
    "return NodeFilter.FILTER_ACCEPT;}});",
    "for(var n=tw.nextNode();n&&nodes.length<200;n=tw.nextNode()){var t=n.nodeValue.trim();",
    "if(total+t.length>8000)break;total+=t.length;nodes.push(n);out.push(t);}",
    "W.pending=nodes;return JSON.stringify(out);})()"
);

/// 고른 글 (입력칸 안의 선택은 보내지 않는다)
pub const SELECTION_TEXT_JS: &str = concat!(
    "(function(){var a=document.activeElement;",
    "if(a&&(a.tagName==='INPUT'||a.tagName==='TEXTAREA'||a.isContentEditable))return '';",
    "var s=getSelection();return s?s.toString().trim().slice(0,2000):'';})()"
);

/// 받은 번역을 모아 둔 마디에 넣는다. 글 마디의 `nodeValue`만 바꾸고 원문은 기억한다.
/// 앞뒤 공백은 원문 것을 둔다. 빈 항목은 원문 그대로. 수가 다르면 아무것도 바꾸지 않는다
pub fn apply_translation_js(items: &[String]) -> String {
    let list: Vec<String> = items.iter().map(|t| crate::site::js_string(t)).collect();
    format!(
        "(function(a){{var W=window.__eveTr;if(!W||!W.pending)return 0;var ns=W.pending;W.pending=null;\
if(ns.length!==a.length)return 0;var k=0;for(var i=0;i<ns.length;i++){{var n=ns[i],o=n.nodeValue,t=a[i].trim();\
if(!t||!n.isConnected)continue;var v=o.match(/^\\s*/)[0]+t+o.match(/\\s*$/)[0];\
W.seen.set(n,1);W.done.push([n,o,v]);n.nodeValue=v;k++;}}return k;}})([{}])",
        list.join(",")
    )
}

/// 번역을 원래대로 (그 뒤 페이지가 바꾼 마디는 두고, 번역한 그대로인 마디만 되돌린다)
pub const RESTORE_JS: &str = concat!(
    "(function(){var W=window.__eveTr;if(!W)return 0;var k=0;",
    "W.done.forEach(function(d){if(d[0].nodeValue===d[2]){d[0].nodeValue=d[1];k++;}});",
    "window.__eveTr=null;return k;})()"
);

/// `COLLECT_TEXT_JS`가 돌려준 JSON을 읽는다. 페이지에서 온 글이니 수·길이를 여기서도 자른다
pub fn pieces_for_ai(json: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Vec<String>>(json) else { return vec![] };
    let mut total = 0;
    let mut out = vec![];
    for p in v.into_iter().take(MAX_PIECES) {
        let n = p.chars().count();
        if total + n > MAX_TRANSLATE {
            break;
        }
        total += n;
        out.push(p);
    }
    out
}

/// 개인정보 가리기를 켰으면 가려질 글이 든 조각은 보내지 않는다 (번역도 하지 않고 원문을 둔다).
/// 돌려주는 것: 보낼 조각의 번호와 글
pub fn split_private(pieces: &[String], mask: bool) -> (Vec<usize>, Vec<String>) {
    pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| !mask || eve_ai::perm::mask_private(p) == **p)
        .map(|(i, p)| (i, p.clone()))
        .unzip()
}

/// 보낸 조각의 번역을 모든 조각 자리에 펼친다 (보내지 않은 자리는 빈 글 = 원문 그대로)
pub fn spread(idx: &[usize], items: Vec<String>, n: usize) -> Vec<String> {
    let mut out = vec![String::new(); n];
    for (i, t) in idx.iter().zip(items) {
        if let Some(slot) = out.get_mut(*i) {
            *slot = t;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_signals() {
        assert_eq!(parse_read("__eve_read__:none"), Some(ReadSignal::None));
        assert_eq!(parse_read("__eve_read__:open"), Some(ReadSignal::Open));
        assert_eq!(parse_read("__eve_read__:close"), Some(ReadSignal::Close));
        assert_eq!(parse_read("__eve_read__:summary"), Some(ReadSignal::Summary));
        assert_eq!(parse_read("__eve_read__:speak"), Some(ReadSignal::Speak));
        assert_eq!(parse_read("__eve_read__:speakend"), Some(ReadSignal::SpeakEnd));
        assert_eq!(parse_read("__eve_read__:novoice"), Some(ReadSignal::NoVoice));
        assert_eq!(parse_read("__eve_read__:other"), None);
        assert_eq!(parse_read("hello"), None);
    }

    #[test]
    fn reader_rebuilds_a_clean_copy() {
        for part in ["__eve_read__:none", "__eve_read__:open", "__eve_read__:close", "Escape", "attachShadow", "SCRIPT"]
        {
            assert!(READER_JS.contains(part), "{part}");
        }
        // 원본을 통째로 복사하지 않고 허락한 속성만 새 요소에 옮긴다 (on* 속성·javascript: 주소가 따라오지 않게)
        assert!(!READER_JS.contains("innerHTML") && !READER_JS.contains("cloneNode"));
        assert!(READER_JS.contains("protocol==='https:'"));
    }

    #[test]
    fn summary_goes_in_as_text() {
        let js = summary_js("요약", &["<img src=x onerror=alert(1)>".to_string(), "둘'째".to_string()]);
        assert!(js.contains(".summary("));
        assert!(js.contains(&crate::site::js_string("<img src=x onerror=alert(1)>")), "글은 JS 문자열로만 넘긴다");
        assert!(ARTICLE_TEXT_JS.contains("innerText"));
    }

    #[test]
    fn ai_is_refused_before_calling() {
        assert_eq!(ai_block(true, true), Some("AI를 쓰지 않을 사이트입니다 (AI 권한 설정)"));
        assert_eq!(ai_block(false, false), Some("먼저 AI를 연결해 주세요"));
        assert_eq!(ai_block(false, true), None);
    }

    #[test]
    fn article_text_is_capped() {
        let t = article_for_ai(&"가".repeat(MAX_ARTICLE + 50));
        assert_eq!(t.chars().count(), MAX_ARTICLE);
    }

    #[test]
    fn speech_reads_paragraph_by_paragraph() {
        assert!(SPEAK_JS.contains("speechSynthesis.cancel()"), "앞서 읽던 것을 멈추고 시작");
        for part in
            ["SpeechSynthesisUtterance", "onend=next", "__eve_read__:novoice", "__eve_read__:speakend", "onstart"]
        {
            assert!(SPEAK_JS.contains(part), "{part}");
        }
        assert!(SPEAK_STOP_JS.contains("cancel()") && SPEAK_STOP_JS.contains("__eveSpeak=null"));
    }

    #[test]
    fn pick_signals() {
        assert_eq!(parse_pick("__eve_pick__:search:hello%20world"), Some((PickAct::Search, "hello world".into())));
        assert_eq!(parse_pick("__eve_pick__:translate:%EC%95%88%EB%85%95"), Some((PickAct::Translate, "안녕".into())));
        assert_eq!(parse_pick("__eve_pick__:ask:x"), Some((PickAct::Ask, "x".into())));
        assert_eq!(parse_pick("__eve_pick__:note:%EB%A9%94"), Some((PickAct::Note, "메".into())));
        assert_eq!(parse_pick("__eve_pick__:delete:x"), None);
        assert_eq!(parse_pick("__eve_pick__:search:%20%20"), None, "빈 글");
        let long = parse_pick(&format!("__eve_pick__:search:{}", "a".repeat(5000))).unwrap();
        assert_eq!(long.1.chars().count(), MAX_PICK);
    }

    #[test]
    fn pick_chip_skips_inputs() {
        for part in ["isContentEditable", "INPUT", "TEXTAREA", "attachShadow", "encodeURIComponent", "__eve_pick__:"] {
            assert!(PICK_JS.contains(part), "{part}");
        }
    }

    #[test]
    fn translation_js_only_touches_text_nodes() {
        let js = apply_translation_js(&["<b>x</b>".into(), "'q'".into()]);
        assert!(js.contains("nodeValue"));
        assert!(!js.contains("innerHTML") && !js.contains("outerHTML"));
        assert!(js.contains(r#""<b>x</b>""#) || js.contains(r#"\u003cb>"#), "글은 JS 문자열로: {js}");
        assert!(RESTORE_JS.contains("nodeValue") && RESTORE_JS.contains("__eveTr"));
        for skip in ["SCRIPT", "STYLE", "TEXTAREA", "INPUT", "isContentEditable"] {
            assert!(COLLECT_TEXT_JS.contains(skip), "{skip}");
        }
    }

    #[test]
    fn pieces_are_capped() {
        let many: Vec<String> = (0..300).map(|i| format!("조각 {i}")).collect();
        let p = pieces_for_ai(&serde_json::to_string(&many).unwrap());
        assert_eq!(p.len(), MAX_PIECES);
        let big = vec!["가".repeat(5000), "나".repeat(5000)];
        let p = pieces_for_ai(&serde_json::to_string(&big).unwrap());
        assert!(p.iter().map(|s| s.chars().count()).sum::<usize>() <= MAX_TRANSLATE, "{}", p.len());
        assert!(pieces_for_ai("not json").is_empty());
    }

    #[test]
    fn masked_pieces_stay_as_they_are() {
        let pieces = vec!["hello".to_string(), "카드 4111 1111 1111 1111".to_string(), "bye".to_string()];
        let (idx, send) = split_private(&pieces, true);
        assert_eq!(idx, [0, 2]);
        assert_eq!(send, ["hello", "bye"]);
        let back = spread(&idx, vec!["안녕".into(), "잘 가".into()], 3);
        assert_eq!(back, ["안녕", "", "잘 가"], "가린 조각은 빈 글 = 원문 그대로");
        let (idx, _) = split_private(&pieces, false);
        assert_eq!(idx, [0, 1, 2]);
    }
}
