//! 위험한 사이트 경고: 요청 필터가 막은 페이지 이동을 탭의 경고 카드로 보이고, 돌아가기·계속·켜기/끄기를 처리한다.
//! 목록은 eve-shield `guard` (공개 malware-filter 목록, 이 컴퓨터에서만 확인).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, RwLock};

use eve_engine::{Engine, PageId};
use eve_shield::guard::{self, Guard, Threat};
use eve_ui::danger::DangerView;

use super::Browser;
use super::hooks::GuardHits;
use crate::tabs::TabId;

/// 위험 목록과 이번 실행의 허락·경고 상태
pub(super) struct GuardState {
    pub list: Arc<RwLock<Guard>>,
    /// "위험을 알고 계속"을 누른 호스트 (이번 실행 동안만)
    pub allowed: Arc<RwLock<HashSet<String>>>,
    /// 설정 "위험한 사이트 경고"
    pub on: Arc<AtomicBool>,
    /// 필터가 막은 페이지 이동 (네트워크 스레드 → 앱)
    pub hits: GuardHits,
    /// 탭마다 보이는 경고
    pub dangers: HashMap<TabId, DangerView>,
    /// 목록을 새로 받는 중이면 결과가 올 곳
    pub update: Option<Receiver<Result<Guard, String>>>,
}

impl GuardState {
    /// 받아 둔 목록을 읽고, 오래됐으면 뒤에서 새로 받는다 (없거나 실패하면 아무것도 막지 않는다)
    pub fn load(dir: Option<&std::path::Path>, on: bool) -> GuardState {
        let update = dir.filter(|d| guard::guard_needs_update(d)).map(|d| {
            let d = d.to_path_buf();
            let (tx, rx) = channel();
            std::thread::Builder::new()
                .name("eve-guard-update".into())
                .spawn(move || {
                    let _ = tx.send(guard::guard_update(&d));
                })
                .ok();
            rx
        });
        GuardState {
            list: Arc::new(RwLock::new(guard::guard_load(dir))),
            allowed: Arc::default(),
            on: Arc::new(AtomicBool::new(on)),
            hits: Arc::new(Mutex::new(Vec::new())),
            dangers: HashMap::new(),
            update,
        }
    }

    /// 경고 카드에 보일 것
    pub fn view(url: &str, threat: Threat) -> DangerView {
        DangerView { host: host(url), url: url.to_string(), phishing: threat == Threat::Phishing }
    }
}

/// 비교할 호스트 (소문자, 끝의 점 없이: 필터 `guard_check`와 같게)
fn host(url: &str) -> String {
    eve_shield::host_of(url).trim_end_matches('.').to_string()
}

impl Browser {
    /// 매 장: 새로 받은 목록으로 바꾸고, 필터가 막은 이동을 그 탭의 경고로
    pub(super) fn guard_tick(&mut self) {
        if let Some(rx) = &self.guard.update
            && let Ok(result) = rx.try_recv()
        {
            self.guard.update = None;
            match result {
                Ok(fresh) => {
                    eprintln!("위험한 사이트 목록 {}개를 새로 받았습니다", fresh.len());
                    if let Ok(mut g) = self.guard.list.write() {
                        *g = fresh;
                    }
                }
                Err(e) => eprintln!("위험한 사이트 목록을 받지 못했습니다: {e}"),
            }
        }
        let hits: Vec<(PageId, String, Threat)> =
            self.guard.hits.lock().map(|mut h| std::mem::take(&mut *h)).unwrap_or_default();
        if !self.guard.dangers.is_empty() {
            // 닫은 탭의 경고는 버린다
            let tabs = &self.tabs;
            self.guard.dangers.retain(|id, _| tabs.iter().any(|t| t.id == *id));
        }
        for (page, url, threat) in hits {
            let Some(tab) = self.pages.tab_of(page) else { continue };
            if self.tabs.iter().any(|t| t.id == tab) {
                self.guard.dangers.insert(tab, GuardState::view(&url, threat));
            } else {
                // Peek·옆 웹 패널: 카드를 띄울 탭이 없으니 막았다고만 알린다
                self.note =
                    Some((format!("위험한 사이트라 열지 않았습니다: {}", host(&url)), std::time::Instant::now()));
            }
            self.window.request_redraw();
        }
    }

    /// 새로고침: 경고를 닫고 다시 불러온다 (아직 걸린 주소면 필터가 다시 막아 경고가 다시 뜬다)
    pub(super) fn guard_reloaded(&mut self) {
        if let Some(t) = self.tabs.get(self.active) {
            self.guard.dangers.remove(&t.id);
        }
    }

    /// 탭이 다른 호스트로 가면 경고를 지운다
    pub(super) fn guard_url_changed(&mut self, tab: TabId, url: &str) {
        if self.guard.dangers.get(&tab).is_some_and(|d| d.host != host(url)) {
            self.guard.dangers.remove(&tab);
        }
    }

    /// 활성 탭의 경고
    pub(super) fn danger_view(&self) -> Option<&DangerView> {
        self.tabs.get(self.active).and_then(|t| self.guard.dangers.get(&t.id))
    }

    /// "안전한 곳으로 돌아가기": 아직 앞 페이지에 있으면 경고만 닫는다.
    /// 걸린 주소가 열렸으면 뒤로 갈 수 있을 때 뒤로, 아니면 새 탭 화면으로
    pub(super) fn danger_back(&mut self) {
        let Some(tab) = self.tabs.get(self.active).map(|t| t.id) else { return };
        let Some(d) = self.guard.dangers.remove(&tab) else { return };
        let state = self.pages.state(tab).cloned().unwrap_or_default();
        let on_bad = state.url.is_empty() || state.url == "about:blank" || host(&state.url) == d.host;
        if !on_bad {
            // 막혀서 이동하지 않았다: 지금 페이지가 그대로 안전한 곳
        } else if state.can_back
            && let Some(p) = self.pages.page(tab)
        {
            self.pages.engine.back(p);
        } else {
            self.close_page_of(tab);
            if let Some(t) = self.tab_mut(tab) {
                t.url.clear();
                t.title.clear();
            }
        }
        self.window.request_redraw();
    }

    /// "위험을 알고 계속": 이번 실행 동안 그 호스트를 허락하고 주소를 다시 연다
    pub(super) fn danger_proceed(&mut self) {
        let Some(tab) = self.tabs.get(self.active).map(|t| t.id) else { return };
        let Some(d) = self.guard.dangers.remove(&tab) else { return };
        if let Ok(mut a) = self.guard.allowed.write() {
            a.insert(d.host.clone());
        }
        match self.pages.page(tab) {
            Some(p) => self.pages.engine.load(p, &d.url),
            None => {
                if let Ok(u) = url::Url::parse(&d.url) {
                    self.new_tab(u);
                }
            }
        }
        self.window.request_redraw();
    }

    pub(super) fn toggle_safe_browsing(&mut self) {
        let on = !self.guard.on.load(Ordering::Relaxed);
        self.guard.on.store(on, Ordering::Relaxed);
        if !on {
            self.guard.dangers.clear();
        }
        self.note = Some((
            if on {
                "위험한 사이트 경고를 켰습니다"
            } else {
                "위험한 사이트 경고를 껐습니다"
            }
            .into(),
            std::time::Instant::now(),
        ));
        self.window.request_redraw();
    }

    pub(super) fn safe_browsing(&self) -> bool {
        self.guard.on.load(Ordering::Relaxed)
    }
}
