//! 페이지에 넣는 스크립트·페이지가 보내는 신호·광고 차단 필터 (0.1.0의 Servo `Delegate`를 엔진 중립으로 옮긴 것).
//!
//! - 불러오기를 시작할 때(`LoadStarted`)와 다 불러왔을 때(`LoadFinished`) 요소 숨기기·사이트 꾸미기·다크·로그인 감시·확장을 넣는다
//! - 페이지 콘솔로 오는 Eve 신호(로그인, 광고 차단용 클래스 목록, 진단)를 읽는다. 로그인 신호는 절대 출력하지 않는다
//! - 광고·추적 요청은 엔진의 네트워크 스레드에서 막고, 페이지마다 막은 수를 센다

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use eve_ai::ext::Extension;
use eve_engine::{PageId, RequestFilter, RequestInfo, RequestVerdict, ResourceKind};
use eve_shield::Shield;

use crate::site::{self, LoginSignal, SiteCfg, Sites};

/// 엔진의 리소스 종류 → eve-shield가 아는 요청 종류 이름 (0.1.0이 Servo에서 받던 이름과 같게)
pub fn destination(k: ResourceKind) -> &'static str {
    match k {
        ResourceKind::Document => "Document",
        ResourceKind::Frame => "IFrame",
        ResourceKind::Script => "Script",
        ResourceKind::Image => "Image",
        ResourceKind::Stylesheet => "Style",
        ResourceKind::Media => "Video",
        ResourceKind::Xhr => "Json",
        ResourceKind::Font => "Font",
        ResourceKind::Other => "Other",
    }
}

/// 광고·추적 요청을 받기 전에 막는다 (페이지 자체로 가는 이동은 막지 않는다, 광고 iframe은 막는다).
/// 엔진의 네트워크 스레드에서 불린다. 페이지 이동이면 그 페이지의 차단 수를 여기서 0으로 한다
/// (`LoadStarted` 이벤트는 늦게 와서, 그때 지우면 이미 센 차단까지 지운다)
pub fn shield_filter(shield: Arc<RwLock<Shield>>, blocked: Arc<Mutex<HashMap<PageId, u32>>>) -> RequestFilter {
    Arc::new(move |r: &RequestInfo| {
        if r.kind == ResourceKind::Document {
            if let Ok(mut b) = blocked.lock() {
                b.remove(&r.page);
            }
            return RequestVerdict::Allow;
        }
        let block = shield.read().map(|s| s.should_block(&r.url, &r.top_url, destination(r.kind))).unwrap_or(false);
        if !block {
            return RequestVerdict::Allow;
        }
        if let Ok(mut b) = blocked.lock() {
            *b.entry(r.page).or_default() += 1;
        }
        RequestVerdict::Block
    })
}

/// 페이지 콘솔 메시지로 온 Eve 신호
#[derive(Clone, Debug, PartialEq)]
pub enum ConsoleAction {
    /// `EVE_DEBUG`가 있을 때만 출력하는 Eve 스크립트의 진단
    Debug(String),
    /// 광고 차단: 페이지에 쓰인 클래스·ID (어느 사이트에나 쓰는 숨기기 규칙을 고른다)
    Collected {
        classes: Vec<String>,
        ids: Vec<String>,
    },
    /// 로그인 감시 스크립트의 신호 (절대 출력하지 않는다)
    Login(LoginSignal),
    Ignore,
}

pub fn console_action(text: &str, debug: bool) -> ConsoleAction {
    if text.starts_with("__eve_dbg__") {
        return if debug { ConsoleAction::Debug(text.to_string()) } else { ConsoleAction::Ignore };
    }
    if let Some((classes, ids)) = eve_shield::parse_collected(text) {
        return ConsoleAction::Collected { classes, ids };
    }
    match site::parse_login_signal(text) {
        Some(sig) => ConsoleAction::Login(sig),
        None => ConsoleAction::Ignore,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadPhase {
    /// 새 문서를 시작했다 (0.1.0의 `HeadParsed` 자리)
    Started,
    /// 다 불러왔다 (0.1.0의 `Complete`)
    Finished,
}

/// 페이지에 넣을 것을 고르는 데 필요한 설정
pub struct HookCtx<'a> {
    pub shield: &'a Shield,
    pub sites: &'a Sites,
    pub web_dark: bool,
    pub watch_logins: bool,
    pub exts: &'a [Extension],
}

fn is_web(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// 이 페이지를 어둡게 볼지 (사이트 예외 > 전체 설정). 웹 페이지만
pub fn dark_for_url(url: &str, global: bool, sites: &Sites) -> Option<bool> {
    is_web(url).then(|| site::dark_for(global, sites.get(&eve_shield::host_of(url))))
}

/// 불러오는 단계에 맞춰 페이지에 넣을 스크립트 (요소 숨기기·사이트 꾸미기·다크·로그인 감시·확장, 다 불러오면 클래스 수집)
pub fn scripts_for(url: &str, phase: LoadPhase, ctx: &HookCtx) -> Vec<String> {
    if !is_web(url) {
        return Vec::new();
    }
    let host = eve_shield::host_of(url);
    let cfg: Option<&SiteCfg> = ctx.sites.get(&host);
    let mut out = Vec::new();
    let hide = ctx.shield.hide_css(url);
    if let Some(js) = site::page_script(hide.as_deref(), cfg) {
        out.push(js);
    }
    if site::dark_for(ctx.web_dark, cfg) {
        out.push(site::dark_js(true));
    }
    if ctx.watch_logins {
        out.push(site::LOGIN_WATCH_JS.to_string());
    }
    if let Some(js) = eve_ai::ext::page_script(ctx.exts, url) {
        out.push(js);
    }
    if phase == LoadPhase::Finished && ctx.shield.active_on(url) {
        out.push(eve_shield::COLLECT_JS.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const AD: &str = "https://www.googletagmanager.com/gtm.js?id=1";
    const PAGE: &str = "https://news.example/article";

    fn req(page: u64, url: &str, kind: ResourceKind) -> RequestInfo {
        RequestInfo { page: PageId(page), url: url.into(), top_url: PAGE.into(), kind }
    }

    #[test]
    fn filter_blocks_ad_but_not_document_and_counts_per_page() {
        let shield = Arc::new(RwLock::new(Shield::fallback()));
        let blocked = Arc::new(Mutex::new(HashMap::new()));
        let f = shield_filter(shield.clone(), blocked.clone());
        // 페이지 자체로 가는 이동은 막지 않는다 (주소가 광고 목록에 있어도)
        assert_eq!(f(&req(1, AD, ResourceKind::Document)), RequestVerdict::Allow);
        assert_eq!(f(&req(1, AD, ResourceKind::Script)), RequestVerdict::Block);
        assert_eq!(f(&req(1, AD, ResourceKind::Script)), RequestVerdict::Block);
        assert_eq!(f(&req(2, AD, ResourceKind::Script)), RequestVerdict::Block);
        assert_eq!(f(&req(1, "https://news.example/app.js", ResourceKind::Script)), RequestVerdict::Allow);
        assert_eq!(*blocked.lock().unwrap(), HashMap::from([(PageId(1), 2), (PageId(2), 1)]));
        // 끄면 막지 않는다
        shield.write().unwrap().enabled = false;
        assert_eq!(f(&req(1, AD, ResourceKind::Script)), RequestVerdict::Allow);
    }

    #[test]
    fn main_document_request_resets_the_count_and_ad_frames_are_blocked() {
        let shield = Arc::new(RwLock::new(Shield::fallback()));
        let blocked = Arc::new(Mutex::new(HashMap::new()));
        let f = shield_filter(shield, blocked.clone());
        assert_eq!(f(&req(1, AD, ResourceKind::Script)), RequestVerdict::Block);
        // 새 페이지로 이동: 그 페이지의 수를 0부터 (이벤트가 늦게 와도 지우지 않게, 필터가 직접)
        assert_eq!(f(&req(1, "https://news.example/next", ResourceKind::Document)), RequestVerdict::Allow);
        assert_eq!(blocked.lock().unwrap().get(&PageId(1)).copied().unwrap_or(0), 0);
        // 광고 iframe은 막는다
        assert_eq!(f(&req(1, "https://stats.g.doubleclick.net/frame", ResourceKind::Frame)), RequestVerdict::Block);
        assert_eq!(blocked.lock().unwrap()[&PageId(1)], 1);
    }

    #[test]
    fn resource_kinds_map_to_shield_destinations() {
        assert_eq!(destination(ResourceKind::Script), "Script");
        assert_eq!(destination(ResourceKind::Image), "Image");
        assert_eq!(destination(ResourceKind::Stylesheet), "Style");
        assert_eq!(destination(ResourceKind::Xhr), "Json");
        assert_eq!(eve_shield::request_type(destination(ResourceKind::Frame)), "sub_frame");
        assert_eq!(eve_shield::request_type(destination(ResourceKind::Media)), "media");
        assert_eq!(eve_shield::request_type(destination(ResourceKind::Font)), "font");
    }

    #[test]
    fn console_debug_only_when_enabled_and_login_never_printed() {
        assert_eq!(console_action("__eve_dbg__ x", true), ConsoleAction::Debug("__eve_dbg__ x".into()));
        assert_eq!(console_action("__eve_dbg__ x", false), ConsoleAction::Ignore);
        assert_eq!(console_action("__eve_has_login__", true), ConsoleAction::Login(LoginSignal::HasForm));
        assert!(matches!(console_action("__eve_login__:me|pw", true), ConsoleAction::Login(_)));
        assert_eq!(console_action("페이지가 쓴 보통 로그", true), ConsoleAction::Ignore);
    }

    #[test]
    fn collected_message_becomes_generic_css_request() {
        assert_eq!(
            console_action("__eve_cls__:ad banner|top", false),
            ConsoleAction::Collected { classes: vec!["ad".into(), "banner".into()], ids: vec!["top".into()] }
        );
    }

    fn ctx<'a>(shield: &'a Shield, sites: &'a Sites, web_dark: bool, watch: bool) -> HookCtx<'a> {
        HookCtx { shield, sites, web_dark, watch_logins: watch, exts: &[] }
    }

    #[test]
    fn scripts_only_for_http_pages() {
        let (sh, sites) = (Shield::fallback(), Sites::new());
        let c = ctx(&sh, &sites, true, true);
        for url in ["about:blank", "file:///tmp/a.html", "data:text/html,x", "eve://settings"] {
            assert!(scripts_for(url, LoadPhase::Started, &c).is_empty(), "{url}");
            assert!(scripts_for(url, LoadPhase::Finished, &c).is_empty(), "{url}");
        }
        let s = scripts_for(PAGE, LoadPhase::Started, &c);
        assert!(s.iter().any(|j| j == site::LOGIN_WATCH_JS));
        assert!(s.iter().any(|j| *j == site::dark_js(true)));
    }

    #[test]
    fn finished_phase_adds_collect_js_when_shield_active() {
        let (mut sh, sites) = (Shield::fallback(), Sites::new());
        sh.enabled = true;
        let c = ctx(&sh, &sites, false, false);
        assert!(!scripts_for(PAGE, LoadPhase::Started, &c).iter().any(|j| j == eve_shield::COLLECT_JS));
        assert!(scripts_for(PAGE, LoadPhase::Finished, &c).iter().any(|j| j == eve_shield::COLLECT_JS));
        sh.enabled = false;
        let c = ctx(&sh, &sites, false, false);
        assert!(!scripts_for(PAGE, LoadPhase::Finished, &c).iter().any(|j| j == eve_shield::COLLECT_JS));
    }

    #[test]
    fn dark_follows_site_exception_over_global() {
        let mut sites = Sites::new();
        sites.insert("news.example".into(), SiteCfg { dark: Some(false), ..Default::default() });
        assert_eq!(dark_for_url(PAGE, true, &sites), Some(false));
        assert_eq!(dark_for_url("https://other.example/", true, &sites), Some(true));
        assert_eq!(dark_for_url("https://other.example/", false, &sites), Some(false));
        assert_eq!(dark_for_url("about:blank", true, &sites), None);
    }
}
