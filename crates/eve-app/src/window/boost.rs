//! 사이트 부스트: 눌러서 요소 숨기기 (설계 17).
//!
//! - 고르기는 페이지에 넣는 JS(`site::ZAP_JS`)가 맡는다. 고른 선택자는 콘솔 신호로 오고, 검증한 것만 사이트 설정에 더한다
//! - 고르기는 Esc(페이지)·배너의 "끝내기"·탭 전환·페이지 이동에서 끝난다
//! - AI 정리: 페이지 구조 요약(`site::OUTLINE_JS`)을 AI에 보내고, 받은 선택자 중 검증한 것만 미리 숨긴다.
//!   "적용"하면 사이트 설정에 저장, "되돌리기"면 아무것도 남지 않는다. AI를 쓰지 않을 사이트에서는 하지 않는다

use std::sync::atomic::Ordering;
use std::time::Instant;

use eve_ai::boost::CleanIdea;
use eve_ai::{AiError, Message, Stop};
use eve_ui::{CleanView, Command};

use super::agent::{Job, JobMsg, Slot, js_slot, spawn_chat};
use super::{Browser, sitejs};
use crate::tabs::TabId;

/// 미리 숨긴 것을 담는 스타일 (사이트 꾸미기의 `eve-site`와 따로)
const PREVIEW_ID: &str = "eve-clean";

/// AI 정리 진행
#[derive(Default)]
pub(super) enum Clean {
    #[default]
    Idle,
    /// 페이지 구조를 읽는 중
    Reading {
        tab: TabId,
        slot: Slot,
    },
    /// AI가 고르는 중
    Working {
        tab: TabId,
        job: Job,
    },
    /// 미리 숨겼다
    Preview {
        tab: TabId,
        idea: CleanIdea,
    },
    Failed(String),
}

impl Clean {
    fn tab(&self) -> Option<TabId> {
        match self {
            Clean::Reading { tab, .. } | Clean::Working { tab, .. } | Clean::Preview { tab, .. } => Some(*tab),
            _ => None,
        }
    }

    /// 카드에 보일 것 (지금 탭의 일이거나 실패 알림일 때)
    pub(super) fn view(&self, active: Option<TabId>) -> Option<CleanView> {
        if self.tab().is_some_and(|t| Some(t) != active) {
            return None;
        }
        match self {
            Clean::Idle => None,
            Clean::Reading { .. } | Clean::Working { .. } => Some(CleanView::Working),
            Clean::Preview { idea, .. } => {
                Some(CleanView::Preview { summary: idea.summary.clone(), count: idea.hide.len() })
            }
            Clean::Failed(m) => Some(CleanView::Failed(m.clone())),
        }
    }
}

/// 선택자들을 숨기는 CSS (선택자는 이미 검증했다: `{ } < ;`가 없다)
pub(super) fn hide_rules(sels: &[String]) -> String {
    sels.iter().map(|s| format!("{s}{{display:none!important}}\n")).collect()
}

/// 미리보기 스타일을 넣거나(`css`) 뺀다(None)
fn preview_js(css: Option<&str>) -> String {
    match css {
        Some(css) => format!(
            "(function(){{var s=document.getElementById('{PREVIEW_ID}');if(!s){{s=document.createElement('style');\
s.id='{PREVIEW_ID}';(document.head||document.documentElement).appendChild(s);}}s.textContent={};}})()",
            sitejs::js_string(css)
        ),
        None => format!("(function(){{var s=document.getElementById('{PREVIEW_ID}');if(s)s.remove();}})()"),
    }
}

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
            Command::AiCleanSite => self.clean_start(),
            Command::AiCleanApply => self.clean_finish(true),
            Command::AiCleanUndo => self.clean_finish(false),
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

    // ── AI 정리 ─────────────────────────────────────────

    fn clean_start(&mut self) {
        self.clean_finish(false);
        let Some(t) = self.tabs.get(self.active) else { return };
        let (tab, url, os) = (t.id, t.url.clone(), t.os_live);
        let fail = if os {
            Some("OS 엔진 탭에서는 AI 정리를 쓸 수 없습니다")
        } else if self.active_host().is_empty() {
            Some("웹 사이트에서만 AI 정리를 쓸 수 있습니다")
        } else if self.ai.perms.site_blocked(&url) {
            Some("AI를 쓰지 않을 사이트입니다 (AI 권한 설정)")
        } else if !self.ai_configured() {
            Some("먼저 AI를 연결해 주세요")
        } else {
            None
        };
        if let Some(m) = fail {
            self.clean = Clean::Failed(m.into());
            return self.window.request_redraw();
        }
        self.zap_end();
        let slot = js_slot(&mut self.pages, tab, sitejs::OUTLINE_JS);
        self.clean = Clean::Reading { tab, slot };
        self.window.request_redraw();
    }

    /// 적용(true): 미리 숨긴 것을 사이트 설정에 저장. 아니면(false) 멈추고 되돌리고 닫는다 (아무것도 저장하지 않는다)
    pub(super) fn clean_finish(&mut self, apply: bool) {
        match std::mem::take(&mut self.clean) {
            Clean::Working { job, .. } => job.cancel.store(true, Ordering::Relaxed),
            Clean::Preview { tab, idea } => {
                if let Some(p) = self.pages.page(tab) {
                    self.run_js(Some(p), &preview_js(None));
                }
                if apply && self.tabs.get(self.active).is_some_and(|t| t.id == tab) {
                    let mut full = false;
                    self.edit_site(|c| {
                        for s in &idea.hide {
                            if !c.add_hide(s) && c.hide.len() >= sitejs::MAX_HIDE {
                                full = true;
                            }
                        }
                    });
                    if full {
                        self.boost_note(format!("한 사이트에서는 {}개까지 숨길 수 있습니다", sitejs::MAX_HIDE));
                    }
                }
            }
            _ => {}
        }
        self.window.request_redraw();
    }

    /// 탭을 바꾸거나 그 탭이 다른 곳으로 가면 정리를 멈춘다 (미리보기도 사라진다)
    pub(super) fn clean_left(&mut self, tab: Option<TabId>) {
        if self.clean.tab().is_some() && (tab.is_none() || self.clean.tab() == tab) {
            self.clean_finish(false);
        }
    }

    /// 매 프레임: 구조 요약을 받으면 AI에 보내고, AI의 답을 받으면 미리 숨긴다
    pub(super) fn clean_tick(&mut self) {
        match &self.clean {
            Clean::Reading { tab, slot } => {
                let tab = *tab;
                let Some(got) = slot.borrow_mut().take() else { return };
                self.clean = match got {
                    Ok(outline) if outline.trim().is_empty() => Clean::Failed("페이지에서 읽을 것이 없습니다".into()),
                    Ok(outline) => {
                        // 페이지가 보낸 글이니 줄 수·줄 길이를 다시 자른다
                        let outline: String = outline
                            .lines()
                            .take(sitejs::MAX_OUTLINE)
                            .map(|l| l.chars().take(400).collect::<String>() + "\n")
                            .collect();
                        let outline =
                            if self.ai.perms.mask_private { eve_ai::perm::mask_private(&outline) } else { outline };
                        let title = self.tab_mut(tab).map(|t| t.title.clone()).unwrap_or_default();
                        let host = self.active_host();
                        let msg = format!("사이트: {host}\n제목: {title}\n\n페이지 구조:\n{outline}");
                        let job = spawn_chat(
                            self.ai.cfg.clone(),
                            self.ai_key(),
                            eve_ai::boost::SYSTEM,
                            vec![eve_ai::boost::clean_tool()],
                            vec![Message::user(msg)],
                            self.egui_ctx.clone(),
                        );
                        Clean::Working { tab, job }
                    }
                    Err(e) => Clean::Failed(format!("페이지를 읽지 못했습니다: {e}")),
                };
                self.window.request_redraw();
            }
            Clean::Working { tab, job } => {
                let tab = *tab;
                let mut done = None;
                while let Ok(m) = job.rx.try_recv() {
                    if let JobMsg::Done(r) = m {
                        done = Some(r);
                    }
                }
                let Some(r) = done else { return };
                let idea = match r {
                    Ok(reply) if matches!(reply.stop, Stop::Refusal(_)) => {
                        Err("AI가 이 사이트는 정리하지 않았습니다".into())
                    }
                    Ok(reply) => CleanIdea::from_message(&reply.message, &sitejs::valid_selector),
                    Err(AiError::Cancelled) => Err("멈췄습니다".into()),
                    Err(e) => Err(e.to_string()),
                };
                // 이미 숨긴 것은 빼고 미리 숨긴다
                let have = self.sites.get(&self.active_host()).map(|c| c.hide.clone()).unwrap_or_default();
                self.clean = match idea.map(|mut i| {
                    i.hide.retain(|s| !have.contains(s));
                    i
                }) {
                    Ok(i) if i.hide.is_empty() => Clean::Failed("더 숨길 것을 찾지 못했습니다".into()),
                    Ok(i) => {
                        if let Some(p) = self.pages.page(tab) {
                            self.run_js(Some(p), &preview_js(Some(&hide_rules(&i.hide))));
                        }
                        Clean::Preview { tab, idea: i }
                    }
                    Err(m) => Clean::Failed(m),
                };
                self.window.request_redraw();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_css_and_js() {
        let css = hide_rules(&["#ad".into(), "div.x > p".into()]);
        assert_eq!(css, "#ad{display:none!important}\ndiv.x > p{display:none!important}\n");
        let js = preview_js(Some(&css));
        assert!(js.contains(PREVIEW_ID) && js.contains("display:none"));
        assert!(preview_js(None).contains("remove()"));
    }

    #[test]
    fn card_shows_only_on_its_tab() {
        let c = Clean::Preview { tab: 7, idea: CleanIdea { hide: vec!["#ad".into()], summary: "광고".into() } };
        assert_eq!(c.view(Some(7)), Some(CleanView::Preview { summary: "광고".into(), count: 1 }));
        assert_eq!(c.view(Some(8)), None);
        assert_eq!(Clean::Failed("x".into()).view(Some(8)), Some(CleanView::Failed("x".into())));
        assert_eq!(Clean::Idle.view(Some(1)), None);
    }
}
