//! 사이트 부스트: 눌러서 요소 숨기기 (설계 17).
//!
//! - 고르기는 페이지에 넣는 JS(`site::ZAP_JS`)가 맡는다. 고른 선택자는 콘솔 신호로 오고, 검증한 것만 사이트 설정에 더한다
//! - 고르기는 Esc(페이지)·배너의 "끝내기"·탭 전환·페이지 이동에서 끝난다

use std::time::Instant;

use eve_ui::Command;

use super::{Browser, sitejs};
use crate::tabs::TabId;

impl Browser {
    fn boost_note(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), Instant::now()));
    }

    /// 사이트 부스트 명령. 처리했으면 true
    pub(super) fn boost_command(&mut self, c: &Command) -> bool {
        match c {
            Command::ZapStart => self.zap_start(),
            Command::ZapEnd => self.zap_end(),
            Command::UnhideAll => {
                self.zap_end();
                self.edit_site(|c| c.hide.clear());
                // 고를 때 바로 숨긴 것(인라인)도 되돌리려면 다시 불러와야 한다
                self.reload_active();
            }
            Command::SetSiteFont(key) => {
                let font = sitejs::SiteFont::from_key(key);
                self.edit_site(|c| c.font = font);
            }
            Command::SetSiteHue(h) => {
                let h = *h % 360;
                self.edit_site(|c| c.hue = h);
            }
            _ => return false,
        }
        true
    }

    fn zap_start(&mut self) {
        let Some(t) = self.tabs.get(self.active) else { return };
        if t.os_live {
            return self.boost_note("OS 엔진 탭에서는 요소를 숨길 수 없습니다");
        }
        if self.active_host().is_empty() {
            return self.boost_note("웹 사이트에서만 요소를 숨길 수 있습니다");
        }
        let id = t.id;
        let Some(p) = self.active_page() else { return };
        if self.zapping.is_some_and(|z| z != id) {
            self.zap_end();
        }
        self.run_js(Some(p), sitejs::ZAP_JS);
        self.zapping = Some(id);
        self.chrome.site_panel = false;
        self.focus_page(Some(p), true);
        self.window.request_redraw();
    }

    /// 고르기를 끝낸다 (고르는 중이 아니면 아무 일도 없다)
    pub(super) fn zap_end(&mut self) {
        if let Some(id) = self.zapping.take() {
            if let Some(p) = self.pages.page(id) {
                self.run_js(Some(p), sitejs::ZAP_STOP_JS);
            }
            self.window.request_redraw();
        }
    }

    /// 페이지가 다른 곳으로 가기 시작했다: 넣은 JS는 사라졌으니 고르기도 끝
    pub(super) fn zap_navigated(&mut self, tab: TabId) {
        if self.zapping == Some(tab) {
            self.zapping = None;
            self.window.request_redraw();
        }
    }

    /// 요소 고르기 콘솔 신호. 고르기를 시작한 탭의 신호만 받는다 (페이지가 멋대로 숨김을 더하지 못하게)
    pub(super) fn zap_signal(&mut self, tab: TabId, sig: sitejs::ZapSignal) {
        if self.zapping != Some(tab) {
            return;
        }
        match sig {
            sitejs::ZapSignal::Pick(sel) => {
                let Some(host) = self.tab_mut(tab).map(|t| eve_shield::host_of(&t.url)).filter(|h| !h.is_empty())
                else {
                    return;
                };
                let added = self.sites.entry(host.clone()).or_default().add_hide(&sel);
                if !added && self.sites.get(&host).is_some_and(|c| c.hide.len() >= sitejs::MAX_HIDE) {
                    self.boost_note(format!("한 사이트에서는 {}개까지 숨길 수 있습니다", sitejs::MAX_HIDE));
                }
                if self.sites.get(&host).is_some_and(|c| c.is_empty()) {
                    self.sites.remove(&host);
                }
            }
            sitejs::ZapSignal::End => self.zapping = None,
        }
        self.window.request_redraw();
    }
}
