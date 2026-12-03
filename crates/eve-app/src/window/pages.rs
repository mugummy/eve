//! 탭과 엔진 페이지 사이 (`docs/superpowers/plans/2026-12-01-cef-app-switch.md` Task 4).
//!
//! - 탭(앱)과 페이지(엔진)를 짝짓고, 엔진이 알린 일을 탭의 `PageState`에 반영한다
//! - 스크립트 결과는 요청할 때 붙인 태그(`R`)와 함께 돌려준다 (탭을 닫으면 늦게 온 결과는 버린다)
//! - 엔진이 만든 새 페이지(`NewPage`)는 앱이 탭으로 받을 때(`adopt`)까지 이벤트를 모아 둔다

use std::collections::HashMap;
use std::sync::Arc;

use eve_engine::{CursorKind, Engine, EvalTicket, PageEvent, PageId};

use crate::tabs::TabId;

/// 탭 하나의 웹 페이지 상태 (엔진이 알린 것)
#[derive(Clone, Debug, PartialEq)]
pub struct PageState {
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub cursor: CursorKind,
    /// 마우스를 올린 링크 주소
    pub status: Option<String>,
    pub audio: bool,
    pub fullscreen: bool,
    pub crashed: bool,
    /// 사이트 아이콘 (그 사이트에 있는 동안만)
    pub favicon: Option<Arc<Favicon>>,
}

/// 사이트 아이콘: RGBA 그림과 그 아이콘을 알린 사이트
#[derive(Debug, PartialEq)]
pub struct Favicon {
    pub rgba: Vec<u8>,
    pub size: [usize; 2],
    pub host: String,
}

impl Default for PageState {
    fn default() -> Self {
        PageState::new("")
    }
}

impl PageState {
    fn new(url: &str) -> PageState {
        PageState {
            url: url.to_string(),
            title: String::new(),
            loading: false,
            can_back: false,
            can_forward: false,
            cursor: CursorKind::Default,
            status: None,
            audio: false,
            fullscreen: false,
            crashed: false,
            favicon: None,
        }
    }

    fn apply(&mut self, ev: &PageEvent) {
        match ev {
            PageEvent::UrlChanged(u) => {
                self.url = u.clone();
                if self.favicon.as_ref().is_some_and(|f| f.host != eve_shield::host_of(u)) {
                    self.favicon = None;
                }
            }
            PageEvent::Favicon { rgba, width, height } => {
                let ok = rgba.len() == *width as usize * *height as usize * 4 && *width > 0 && *height > 0;
                self.favicon = ok.then(|| {
                    Arc::new(Favicon {
                        rgba: rgba.clone(),
                        size: [*width as usize, *height as usize],
                        host: eve_shield::host_of(&self.url),
                    })
                });
            }
            PageEvent::TitleChanged(t) => self.title = t.clone(),
            PageEvent::LoadState { loading, can_back, can_forward } => {
                self.loading = *loading;
                self.can_back = *can_back;
                self.can_forward = *can_forward;
            }
            PageEvent::Cursor(c) => self.cursor = *c,
            PageEvent::StatusText(s) => self.status = s.clone(),
            PageEvent::AudioPlaying(a) => self.audio = *a,
            PageEvent::Fullscreen(f) => self.fullscreen = *f,
            PageEvent::Crashed => self.crashed = true,
            _ => {}
        }
    }
}

type Reply<R> = (R, Result<serde_json::Value, String>);

pub struct Pages<E: Engine, R> {
    pub engine: E,
    by_tab: HashMap<TabId, PageId>,
    by_page: HashMap<PageId, TabId>,
    states: HashMap<TabId, PageState>,
    /// 엔진이 만들었지만 아직 탭이 아닌 새 페이지 → (처음 주소, 그동안 온 일)
    unadopted: HashMap<PageId, (String, Vec<PageEvent>)>,
    /// `adopt`할 때 꺼낸 일: 다음 `update`가 먼저 돌려준다
    queued: Vec<(TabId, PageEvent)>,
    pending: HashMap<EvalTicket, (TabId, R)>,
    replies: Vec<Reply<R>>,
    /// 다운로드 소식: 탭과 상관없이 앱이 받는다 (탭을 닫아도 다운로드는 계속된다)
    downloads: Vec<(PageId, PageEvent)>,
}

impl<E: Engine, R> Pages<E, R> {
    pub fn new(engine: E) -> Self {
        Pages {
            engine,
            by_tab: HashMap::new(),
            by_page: HashMap::new(),
            states: HashMap::new(),
            unadopted: HashMap::new(),
            queued: Vec::new(),
            pending: HashMap::new(),
            replies: Vec::new(),
            downloads: Vec::new(),
        }
    }

    /// 탭에 새 페이지를 연다 (이미 있으면 그 페이지는 닫는다: 깨우기·충돌 뒤 다시 열기)
    pub fn open(&mut self, tab: TabId, url: &str, size: (u32, u32), scale: f32) -> PageId {
        self.detach(tab, true);
        let page = self.engine.create_page(url, size, scale);
        self.attach(tab, page, PageState::new(url));
        page
    }

    /// 엔진이 만든 새 페이지(`NewPage`)를 탭에 붙인다. 그동안 온 일은 상태에 반영하고 다음 `update`에서 돌려준다
    pub fn adopt(&mut self, tab: TabId, page: PageId) {
        self.detach(tab, true);
        let (url, early) = self.unadopted.remove(&page).unwrap_or_default();
        let mut state = PageState::new(&url);
        for ev in &early {
            state.apply(ev);
        }
        self.queued.extend(early.into_iter().map(|ev| (tab, ev)));
        self.attach(tab, page, state);
    }

    /// 탭의 페이지를 닫고 상태를 지운다 (늦게 온 일·결과는 버린다)
    pub fn close(&mut self, tab: TabId) {
        self.detach(tab, true);
    }

    /// 페이지를 다른 탭 번호로 옮긴다 (닫거나 다시 불러오지 않는다: 미리보기를 탭으로)
    pub fn rename(&mut self, from: TabId, to: TabId) {
        if from == to {
            return;
        }
        self.detach(to, true);
        let Some(page) = self.by_tab.remove(&from) else { return };
        self.by_tab.insert(to, page);
        self.by_page.insert(page, to);
        if let Some(st) = self.states.remove(&from) {
            self.states.insert(to, st);
        }
        for (t, _) in self.pending.values_mut() {
            if *t == from {
                *t = to;
            }
        }
        for (t, _) in &mut self.queued {
            if *t == from {
                *t = to;
            }
        }
    }

    /// 엔진을 꺼내 끈다 (앱을 끝낼 때)
    pub fn into_engine(self) -> E {
        self.engine
    }

    pub fn page(&self, tab: TabId) -> Option<PageId> {
        self.by_tab.get(&tab).copied()
    }

    pub fn tab_of(&self, page: PageId) -> Option<TabId> {
        self.by_page.get(&page).copied()
    }

    /// 보이는 페이지 중 전체 화면인 것 (영상 전체 화면: 창을 전체 화면으로 바꾸고 UI 없이 그 페이지만)
    pub fn fullscreen_page(&self, shown: &[PageId]) -> Option<PageId> {
        shown.iter().copied().find(|p| self.tab_of(*p).and_then(|t| self.state(t)).is_some_and(|s| s.fullscreen))
    }

    pub fn state(&self, tab: TabId) -> Option<&PageState> {
        self.states.get(&tab)
    }

    /// 스크립트를 실행한다. 결과는 `take_replies`에서 `tag`와 함께. 탭에 페이지가 없으면 false
    pub fn eval(&mut self, tab: TabId, js: &str, tag: R) -> bool {
        let Some(page) = self.page(tab) else { return false };
        let t = self.engine.eval(page, js);
        self.pending.insert(t, (tab, tag));
        true
    }

    /// 엔진을 돌리고 알린 일을 상태에 반영한다. 앱이 반응할 일을 (탭, 일)로 돌려준다.
    /// `NewPage`는 여는 페이지의 탭으로 온다
    pub fn update(&mut self) -> Vec<(TabId, PageEvent)> {
        self.engine.pump();
        let mut out = std::mem::take(&mut self.queued);
        for (page, ev) in self.engine.drain_events() {
            if matches!(ev, PageEvent::Download { .. }) {
                self.downloads.push((page, ev));
                continue;
            }
            if let PageEvent::NewPage { page: child, url, .. } = &ev {
                self.unadopted.entry(*child).or_insert_with(|| (url.clone(), Vec::new()));
            }
            if let Some(tab) = self.tab_of(page) {
                if let Some(s) = self.states.get_mut(&tab) {
                    s.apply(&ev);
                }
                out.push((tab, ev));
            } else if let Some((_, early)) = self.unadopted.get_mut(&page) {
                early.push(ev);
            }
        }
        for (t, r) in self.engine.drain_evals() {
            if let Some((tab, tag)) = self.pending.remove(&t)
                && self.by_tab.contains_key(&tab)
            {
                self.replies.push((tag, r));
            }
        }
        out
    }

    /// 쌓인 다운로드 소식 (시작한 페이지, 소식)
    pub fn take_downloads(&mut self) -> Vec<(PageId, PageEvent)> {
        std::mem::take(&mut self.downloads)
    }

    pub fn take_replies(&mut self) -> Vec<Reply<R>> {
        std::mem::take(&mut self.replies)
    }

    fn attach(&mut self, tab: TabId, page: PageId, state: PageState) {
        self.by_tab.insert(tab, page);
        self.by_page.insert(page, tab);
        self.states.insert(tab, state);
    }

    fn detach(&mut self, tab: TabId, close: bool) {
        if let Some(page) = self.by_tab.remove(&tab) {
            self.by_page.remove(&page);
            if close {
                self.engine.close_page(page);
            }
        }
        self.states.remove(&tab);
        self.pending.retain(|_, (t, _)| *t != tab);
        self.queued.retain(|(t, _)| *t != tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eve_engine::{FakeEngine, OpenKind};

    type P = Pages<FakeEngine, &'static str>;

    fn opened() -> (P, PageId) {
        let mut p = P::new(FakeEngine::default());
        let id = p.open(1, "https://a.example/", (800, 600), 1.0);
        (p, id)
    }

    #[test]
    fn download_events_reach_the_app_even_without_a_tab() {
        let (mut p, id) = opened();
        let dl = |id| PageEvent::Download {
            id,
            name: "a".into(),
            url: "u".into(),
            received: 1,
            total: None,
            speed: 0,
            state: eve_engine::DownloadState::InProgress,
        };
        p.engine.push_event(id, dl(1));
        // 탭이 닫힌 페이지 (엔진이 다운로드가 끝날 때까지 남겨 둔 것)
        p.engine.push_event(PageId(999), dl(2));
        let out = p.update();
        assert!(out.iter().all(|(_, ev)| !matches!(ev, PageEvent::Download { .. })), "탭 이벤트로 섞이지 않는다");
        let got: Vec<(PageId, u32)> = p
            .take_downloads()
            .into_iter()
            .filter_map(|(pg, ev)| match ev {
                PageEvent::Download { id, .. } => Some((pg, id)),
                _ => None,
            })
            .collect();
        assert_eq!(got, vec![(id, 1), (PageId(999), 2)]);
        assert!(p.take_downloads().is_empty());
    }

    #[test]
    fn fullscreen_ends_when_its_page_is_not_shown() {
        let (mut p, id) = opened();
        p.engine.push_event(id, PageEvent::Fullscreen(true));
        p.update();
        assert_eq!(p.fullscreen_page(&[id]), Some(id));
        assert_eq!(p.fullscreen_page(&[]), None, "다른 탭으로 바뀌면 전체 화면이 아니다");
        p.engine.push_event(id, PageEvent::Fullscreen(false));
        p.update();
        assert_eq!(p.fullscreen_page(&[id]), None);
    }

    #[test]
    fn favicon_belongs_to_its_site() {
        let (mut p, id) = opened();
        p.engine.push_event(id, PageEvent::UrlChanged("https://a.example/x".into()));
        p.engine.push_event(id, PageEvent::Favicon { rgba: vec![255; 4 * 4], width: 2, height: 2 });
        p.update();
        let f = p.state(1).unwrap().favicon.clone().expect("아이콘");
        assert_eq!((f.size, f.host.as_str()), ([2, 2], "a.example"));
        // 같은 사이트 안에서 옮겨 가면 그대로, 다른 사이트로 가면 지운다 (새 사이트가 알릴 때까지)
        p.engine.push_event(id, PageEvent::UrlChanged("https://a.example/y".into()));
        p.update();
        assert!(p.state(1).unwrap().favicon.is_some());
        p.engine.push_event(id, PageEvent::UrlChanged("https://b.example/".into()));
        p.update();
        assert!(p.state(1).unwrap().favicon.is_none());
        // 크기가 맞지 않는 아이콘은 버린다
        p.engine.push_event(id, PageEvent::Favicon { rgba: vec![0; 3], width: 2, height: 2 });
        p.update();
        assert!(p.state(1).unwrap().favicon.is_none());
    }

    #[test]
    fn events_update_page_state() {
        let (mut p, id) = opened();
        for ev in [
            PageEvent::UrlChanged("https://a.example/x".into()),
            PageEvent::TitleChanged("에이".into()),
            PageEvent::LoadState { loading: true, can_back: true, can_forward: false },
            PageEvent::Cursor(CursorKind::Pointer),
            PageEvent::StatusText(Some("https://b.example/".into())),
            PageEvent::AudioPlaying(true),
            PageEvent::Fullscreen(true),
        ] {
            p.engine.push_event(id, ev);
        }
        let out = p.update();
        assert_eq!(out.len(), 7);
        assert!(out.iter().all(|(t, _)| *t == 1));
        let s = p.state(1).unwrap();
        assert_eq!((s.url.as_str(), s.title.as_str()), ("https://a.example/x", "에이"));
        assert!(s.loading && s.can_back && !s.can_forward);
        assert_eq!(s.cursor, CursorKind::Pointer);
        assert_eq!(s.status.as_deref(), Some("https://b.example/"));
        assert!(s.audio && s.fullscreen && !s.crashed);
    }

    #[test]
    fn open_sets_url_before_any_event() {
        let (p, id) = opened();
        assert_eq!(p.page(1), Some(id));
        assert_eq!(p.tab_of(id), Some(1));
        assert_eq!(p.state(1).unwrap().url, "https://a.example/");
        assert_eq!(p.engine.calls, ["create https://a.example/"]);
    }

    #[test]
    fn replies_return_with_their_tags() {
        let (mut p, _) = opened();
        p.open(2, "https://b.example/", (800, 600), 1.0);
        assert!(p.eval(1, "1", "first"));
        assert!(p.eval(2, "2", "second"));
        assert!(!p.eval(9, "x", "no tab"));
        // 결과는 순서가 바뀌어 온다
        p.engine.resolve_eval(EvalTicket(2), Ok(serde_json::json!(2)));
        p.engine.resolve_eval(EvalTicket(1), Ok(serde_json::json!(1)));
        p.update();
        let mut r = p.take_replies();
        r.sort_by_key(|(t, _)| *t);
        assert_eq!(r, [("first", Ok(serde_json::json!(1))), ("second", Ok(serde_json::json!(2)))]);
        assert!(p.take_replies().is_empty());
    }

    #[test]
    fn events_before_adoption_are_kept() {
        let (mut p, opener) = opened();
        let child = PageId(50);
        p.engine.push_event(
            opener,
            PageEvent::NewPage { page: child, url: "https://c.example/".into(), kind: OpenKind::Popup },
        );
        // 새 페이지의 일이 앱이 받기 전에 온다
        p.engine.push_event(child, PageEvent::TitleChanged("로그인".into()));
        let out = p.update();
        assert_eq!(
            out,
            [(1, PageEvent::NewPage { page: child, url: "https://c.example/".into(), kind: OpenKind::Popup })]
        );
        p.adopt(2, child);
        assert_eq!(p.state(2).unwrap().title, "로그인");
        assert_eq!(p.state(2).unwrap().url, "https://c.example/");
        // 모아 둔 일은 다음 update에서 그 탭의 일로 나온다
        assert_eq!(p.update(), [(2, PageEvent::TitleChanged("로그인".into()))]);
    }

    #[test]
    fn closed_tab_drops_late_events_and_replies() {
        let (mut p, id) = opened();
        assert!(p.eval(1, "1", "late"));
        p.close(1);
        assert_eq!(p.page(1), None);
        assert!(p.state(1).is_none());
        p.engine.push_event(id, PageEvent::TitleChanged("늦게".into()));
        p.engine.resolve_eval(EvalTicket(1), Ok(serde_json::json!(1)));
        assert!(p.update().is_empty());
        assert!(p.take_replies().is_empty());
    }

    #[test]
    fn crashed_page_marks_tab_and_reopen_clears() {
        let (mut p, id) = opened();
        p.engine.push_event(id, PageEvent::Crashed);
        p.update();
        assert!(p.state(1).unwrap().crashed);
        let again = p.open(1, "https://a.example/", (800, 600), 1.0);
        assert_ne!(again, id);
        assert!(!p.state(1).unwrap().crashed);
        assert_eq!(p.tab_of(id), None, "이전 페이지는 닫았다");
        assert!(p.engine.calls.contains(&"close".to_string()));
    }

    #[test]
    fn rename_moves_page_without_reloading() {
        let (mut p, id) = opened();
        p.engine.push_event(id, PageEvent::TitleChanged("미리보기".into()));
        p.update();
        assert!(p.eval(1, "1", "pending"));
        p.rename(1, 5);
        assert_eq!((p.page(1), p.page(5)), (None, Some(id)));
        assert_eq!(p.tab_of(id), Some(5));
        assert_eq!(p.state(5).unwrap().title, "미리보기");
        assert_eq!(p.engine.calls, ["create https://a.example/", "eval 1"], "닫거나 다시 열지 않는다");
        p.engine.resolve_eval(EvalTicket(1), Ok(serde_json::json!(1)));
        p.engine.push_event(id, PageEvent::TitleChanged("탭".into()));
        assert_eq!(p.update(), [(5, PageEvent::TitleChanged("탭".into()))]);
        assert_eq!(p.take_replies().len(), 1, "옮기기 전 요청의 결과도 받는다");
    }
}
