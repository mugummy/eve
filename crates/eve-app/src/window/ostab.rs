//! OS 엔진 탭: 저작권 보호 영상 사이트를 탭 하나만 OS 내장 엔진(WebView2·WKWebView)으로 연다 (설계 8).
//!
//! - 들어가는 길: 사이트 목록(`eve_osweb::sites`)에 맞는 주소를 크롬 엔진이 불러오기 시작할 때,
//!   크롬 엔진이 Widevine을 못 쓴다고 알릴 때(`DRM_DENIED`), 또는 팔레트 "OS 엔진으로 열기"
//! - 웹뷰는 Eve 창의 자식 창이라 Eve가 그린 패널 위에 올라온다: 매 화면 페이지 자리에서 떠 있는 UI를 비켜 놓는다 (`carve`)
//! - 이 탭에는 크롬 엔진 페이지가 없다 (`Tab::page`가 비고 `os_live`가 참). 재우지 않고, 타일에는 들어가지 않는다

use std::time::Instant;

use eve_osweb::{OsEvent, OsWeb, Rect, carve, sites};
use url::Url;

use eve_ui::Command;

use super::Browser;
use crate::reveal;
use crate::tabs::TabId;

/// 크롬 엔진 페이지가 Widevine을 거절당했을 때 콘솔로 보내는 신호
pub const DRM_DENIED: &str = "__eve_drm_denied__";

/// 크롬 엔진 페이지에 넣는 스크립트: Widevine 요청이 거절되면 알린다 (재생은 막지 않는다)
pub const DRM_DENIED_JS: &str = "(function(){var n=navigator;if(!n.requestMediaKeySystemAccess||n.__eveDrm)return;\
n.__eveDrm=1;var o=n.requestMediaKeySystemAccess.bind(n);\
n.requestMediaKeySystemAccess=function(k,c){var p=o(k,c);\
if(k==='com.widevine.alpha'){p.catch(function(){console.log('__eve_drm_denied__');});}return p;};})()";

pub fn is_drm_denied(text: &str) -> bool {
    text == DRM_DENIED
}

/// 크롬 엔진으로 이 주소를 열려 할 때 OS 엔진으로 바꿀지
pub fn should_switch(url: &str, auto: bool, no_auto: bool) -> bool {
    if !auto || no_auto {
        return false;
    }
    let Ok(u) = Url::parse(url) else { return false };
    matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(sites::drm_site)
}

impl Browser {
    fn os_note(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), Instant::now()));
    }

    /// 탭 `i`를 OS 엔진으로 연다 (크롬 엔진 페이지는 닫는다). 지원하지 않거나 실패하면 그대로
    pub(super) fn open_in_os(&mut self, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        if t.os_live {
            return;
        }
        if !eve_osweb::supported() {
            return self.os_note(eve_osweb::view::UNSUPPORTED);
        }
        let id = t.id;
        let url =
            self.pages.state(id).map(|s| s.url.clone()).filter(|u| !u.is_empty()).unwrap_or_else(|| t.url.clone());
        if !url.starts_with("http") {
            return self.os_note("웹 주소만 OS 엔진으로 열 수 있습니다");
        }
        let dir = self.dir.as_ref().map(|d| d.join("osweb"));
        let web = self.osweb.get_or_insert_with(|| OsWeb::new(dir));
        // 자리는 다음 화면에서 맞춘다. 그때까지는 숨겨 둔다
        match web.open(&*self.window, &url, Rect::new(0.0, 0.0, 1.0, 1.0)) {
            Ok(v) => {
                v.show(false);
                self.os_views.insert(id, v);
                self.close_page_of(id);
                let t = &mut self.tabs[i];
                t.page = None;
                t.url = url;
                t.os_live = true;
                t.os_want = true;
                t.waking = false;
                t.thumb_tex = None;
                self.os_note(format!(
                    "저작권 보호 영상이 재생되도록 이 탭을 {} 엔진으로 열었습니다",
                    eve_osweb::engine_name()
                ));
            }
            Err(e) => self.os_note(format!("OS 엔진을 열지 못했습니다: {e}")),
        }
        self.window.request_redraw();
    }

    /// 탭 `i`를 크롬 엔진으로 되돌린다. 이 탭은 다시 자동으로 바꾸지 않는다
    pub(super) fn back_to_chrome(&mut self, i: usize) {
        let Some(t) = self.tabs.get_mut(i) else { return };
        if !t.os_live && !t.os_want {
            return;
        }
        let id = t.id;
        if let Some(v) = self.os_views.remove(&id)
            && let Some(u) = v.url().filter(|u| u.starts_with("http"))
        {
            t.url = u;
        }
        t.os_live = false;
        t.os_want = false;
        t.no_auto_os = true;
        let url = t.url_or_blank();
        let page = self.open_page(id, &url);
        self.tabs[i].page = Some(page);
        if i == self.active {
            self.focus_page(Some(page), true);
        }
        self.window.request_redraw();
    }

    /// 깨울 때: OS 엔진 탭이면 OS 엔진으로 연다 (지원하지 않으면 크롬 엔진으로). 처리했으면 true
    pub(super) fn wake_os(&mut self, i: usize) -> bool {
        if !self.tabs.get(i).is_some_and(|t| t.os_want && !t.os_live) || !eve_osweb::supported() {
            if let Some(t) = self.tabs.get_mut(i) {
                t.os_want = false;
            }
            return false;
        }
        self.open_in_os(i);
        self.tabs[i].os_live
    }

    /// 크롬 엔진이 이 주소를 불러오기 시작했다: 목록의 사이트면 OS 엔진으로 바꿀 탭으로 적어 둔다
    pub(super) fn os_check_url(&mut self, tab: TabId, url: &str) {
        let no_auto = self.tab_mut(tab).is_some_and(|t| t.no_auto_os);
        if eve_osweb::supported() && should_switch(url, self.os_auto, no_auto) && !self.os_pending.contains(&tab) {
            self.os_pending.push(tab);
        }
    }

    /// 크롬 엔진이 Widevine을 거절당했다
    pub(super) fn os_denied(&mut self, tab: TabId) {
        let no_auto = self.tab_mut(tab).is_some_and(|t| t.no_auto_os);
        if eve_osweb::supported() && self.os_auto && !no_auto && !self.os_pending.contains(&tab) {
            self.os_pending.push(tab);
        }
    }

    /// 크롬 엔진 페이지에 넣을 DRM 감시 스크립트 (켜져 있을 때만)
    pub(super) fn os_watch_js(&self) -> Option<&'static str> {
        (eve_osweb::supported() && self.os_auto).then_some(DRM_DENIED_JS)
    }

    /// 루프마다: 바꿀 탭을 바꾸고, 웹뷰 소식(제목·주소·새 창)을 탭에 옮긴다
    pub(super) fn os_pump(&mut self) {
        for id in std::mem::take(&mut self.os_pending) {
            if let Some(i) = self.index_of(id) {
                self.open_in_os(i);
            }
        }
        if self.os_views.is_empty() {
            return;
        }
        // 어느 공간에도 없는 탭의 웹뷰는 닫는다 (다른 공간의 탭은 `os_sync`가 숨긴다)
        let alive = |b: &Browser, id: TabId| {
            b.tabs.iter().any(|t| t.id == id) || b.spaces.iter().any(|s| s.tabs.iter().any(|t| t.id == id))
        };
        let gone: Vec<TabId> = self.os_views.keys().copied().filter(|id| !alive(self, *id)).collect();
        for id in gone {
            self.os_views.remove(&id);
        }
        let mut news: Vec<(TabId, OsEvent)> = vec![];
        for (id, v) in &self.os_views {
            news.extend(v.take_events().into_iter().map(|e| (*id, e)));
        }
        let changed = !news.is_empty();
        for (id, e) in news {
            match e {
                OsEvent::Title(title) => {
                    if let Some(t) = self.tab_mut(id) {
                        t.title = title;
                    }
                }
                OsEvent::Url(u) => {
                    if let Some(t) = self.tab_mut(id)
                        && u.starts_with("http")
                    {
                        t.url = u;
                    }
                }
                // 새 창 요청은 새 탭으로 (그 사이트가 목록에 있으면 다시 OS 엔진으로 간다)
                OsEvent::NewWindow(u) => {
                    if let Ok(u) = Url::parse(&u) {
                        self.new_tab(u);
                    }
                }
                OsEvent::Loaded | OsEvent::Ipc(_) => {}
            }
        }
        if changed {
            self.window.request_redraw();
        }
    }

    /// 매 화면: 보이는 OS 엔진 탭의 웹뷰를 페이지 자리에서 떠 있는 UI를 비켜 놓고, 나머지는 숨긴다
    pub(super) fn os_sync(&mut self, page: Option<egui::Rect>, covers: &[egui::Rect]) {
        if self.os_views.is_empty() {
            return;
        }
        let s = self.scale();
        let px = |r: egui::Rect| Rect::new(r.min.x * s, r.min.y * s, r.width() * s, r.height() * s);
        let active = self.tabs.get(self.active).filter(|t| t.os_live).map(|t| t.id);
        let place = match (active, page) {
            (Some(_), Some(r)) if !self.os_hidden() => {
                let cs: Vec<Rect> = covers.iter().map(|c| px(*c)).collect();
                carve(px(r), &cs)
            }
            _ => None,
        };
        for (id, v) in &self.os_views {
            match place {
                Some(r) if Some(*id) == active => {
                    if self.os_shown.get(id) != Some(&r) {
                        v.set_bounds(r);
                        if !self.os_shown.contains_key(id) {
                            v.show(true);
                        }
                        self.os_shown.insert(*id, r);
                    }
                }
                _ => {
                    if self.os_shown.remove(id).is_some() {
                        v.show(false);
                    }
                }
            }
        }
        self.os_shown.retain(|id, _| self.os_views.contains_key(id));
    }

    /// 웹뷰를 통째로 숨길 때: 팔레트(주소 입력)·Peek이 열려 있을 때 (화면 한가운데를 덮는다)
    fn os_hidden(&self) -> bool {
        self.chrome.address_open() || self.peek.is_some()
    }

    /// 팔레트·배지의 OS 엔진 명령. 처리했으면 true
    pub(super) fn os_command(&mut self, c: &Command) -> bool {
        match c {
            Command::OpenInOsEngine => self.open_in_os(self.active),
            Command::BackToChrome => self.back_to_chrome(self.active),
            Command::OpenInDefaultBrowser => {
                let url = self.active_os().and_then(|v| v.url()).unwrap_or_else(|| self.tabs[self.active].url.clone());
                if let Err(e) = reveal::open_url(&url) {
                    self.os_note(format!("기본 브라우저로 열지 못했습니다: {e}"));
                }
            }
            _ => return false,
        }
        true
    }

    /// 지금 탭이 OS 엔진이면 그 웹뷰
    pub(super) fn active_os(&self) -> Option<&eve_osweb::OsView> {
        let t = self.tabs.get(self.active).filter(|t| t.os_live)?;
        self.os_views.get(&t.id)
    }

    /// 키보드를 Eve로 되돌린다 (Eve의 UI를 누르면)
    pub(super) fn os_release_keys(&self) {
        if let Some(v) = self.active_os() {
            v.focus_parent();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_only_drm_sites_when_auto_and_not_refused() {
        assert!(should_switch("https://www.netflix.com/watch/1", true, false));
        assert!(!should_switch("https://www.netflix.com/", false, false), "자동 끔");
        assert!(!should_switch("https://www.netflix.com/", true, true), "사용자가 되돌린 탭");
        assert!(!should_switch("https://www.youtube.com/", true, false));
        assert!(!should_switch("about:blank", true, false));
        assert!(!should_switch("file:///netflix.com", true, false));
    }

    #[test]
    fn drm_denied_signal_is_recognized() {
        assert!(DRM_DENIED_JS.contains(DRM_DENIED));
        assert!(is_drm_denied(DRM_DENIED));
        assert!(!is_drm_denied("__eve_dbg__ x"));
    }
}
