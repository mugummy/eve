//! 시험용 엔진: 받은 명령을 기록하고, 이벤트와 스크립트 결과를 시험에서 넣는다.

use crate::api::*;

type EvalResult = (EvalTicket, Result<serde_json::Value, String>);

#[derive(Default)]
pub struct FakeEngine {
    /// 받은 명령 ("create <url>", "load <url>", "back" …) 순서대로
    pub calls: Vec<String>,
    next_page: u64,
    next_ticket: u64,
    events: Vec<(PageId, PageEvent)>,
    evals: Vec<EvalResult>,
    frames: std::collections::HashMap<PageId, Frame>,
    filter: Option<RequestFilter>,
}

impl FakeEngine {
    /// 엔진이 보낸 것처럼 이벤트를 넣는다
    pub fn push_event(&mut self, id: PageId, ev: PageEvent) {
        self.events.push((id, ev));
    }

    /// 스크립트 결과를 넣는다
    pub fn resolve_eval(&mut self, t: EvalTicket, v: Result<serde_json::Value, String>) {
        self.evals.push((t, v));
    }

    /// 화면을 넣는다
    pub fn push_frame(&mut self, id: PageId, f: Frame) {
        self.frames.insert(id, f);
    }

    /// 설정된 요청 필터로 판단한다 (없으면 허용)
    pub fn check_request(&self, r: &RequestInfo) -> RequestVerdict {
        self.filter.as_ref().map_or(RequestVerdict::Allow, |f| f(r))
    }
}

impl Engine for FakeEngine {
    fn create_page(&mut self, url: &str, _size: (u32, u32), _scale: f32) -> PageId {
        self.next_page += 1;
        self.calls.push(format!("create {url}"));
        PageId(self.next_page)
    }
    fn close_page(&mut self, _id: PageId) {
        self.calls.push("close".into());
    }
    fn load(&mut self, _id: PageId, url: &str) {
        self.calls.push(format!("load {url}"));
    }
    fn back(&mut self, _id: PageId) {
        self.calls.push("back".into());
    }
    fn forward(&mut self, _id: PageId) {
        self.calls.push("forward".into());
    }
    fn reload(&mut self, _id: PageId) {
        self.calls.push("reload".into());
    }
    fn stop(&mut self, _id: PageId) {
        self.calls.push("stop".into());
    }
    fn resize(&mut self, _id: PageId, size: (u32, u32), _scale: f32) {
        let (w, h) = clamp_size(size.0, size.1);
        self.calls.push(format!("resize {w}x{h}"));
    }
    fn set_visible(&mut self, _id: PageId, visible: bool) {
        self.calls.push(format!("visible {visible}"));
    }
    fn set_muted(&mut self, _id: PageId, muted: bool) {
        self.calls.push(format!("muted {muted}"));
    }
    fn send_input(&mut self, _id: PageId, ev: InputEvent) {
        self.calls.push(format!("input {ev:?}"));
    }
    fn eval(&mut self, _id: PageId, js: &str) -> EvalTicket {
        self.next_ticket += 1;
        self.calls.push(format!("eval {js}"));
        EvalTicket(self.next_ticket)
    }
    fn set_request_filter(&mut self, f: RequestFilter) {
        self.filter = Some(f);
    }
    fn set_dark(&mut self, _id: PageId, dark: bool) {
        self.calls.push(format!("dark {dark}"));
    }
    fn begin_frame(&mut self, _id: PageId) {
        self.calls.push("begin_frame".into());
    }
    fn invalidate(&mut self, _id: PageId) {
        self.calls.push("invalidate".into());
    }
    fn exit_fullscreen(&mut self, _id: PageId) {
        self.calls.push("exit_fullscreen".into());
    }
    fn download_action(&mut self, id: u32, action: DownloadAction) {
        self.calls.push(format!("download {id} {action:?}"));
    }
    fn start_download(&mut self, _page: PageId, url: &str) {
        self.calls.push(format!("start_download {url}"));
    }
    fn cancel_drag(&mut self, _id: PageId) {
        self.calls.push("cancel_drag".into());
    }
    fn edit(&mut self, _id: PageId, cmd: EditCommand) {
        self.calls.push(format!("edit {cmd:?}"));
    }
    fn pump(&mut self) {}
    fn drain_events(&mut self) -> Vec<(PageId, PageEvent)> {
        std::mem::take(&mut self.events)
    }
    fn drain_evals(&mut self) -> Vec<EvalResult> {
        std::mem::take(&mut self.evals)
    }
    fn take_frame(&mut self, id: PageId) -> Option<Frame> {
        self.frames.remove(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_page_returns_distinct_ids() {
        let mut e = FakeEngine::default();
        let a = e.create_page("about:blank", (800, 600), 1.0);
        let b = e.create_page("about:blank", (800, 600), 1.0);
        assert_ne!(a, b);
    }

    #[test]
    fn resize_clamps_zero_to_one() {
        assert_eq!(clamp_size(0, 0), (1, 1));
        assert_eq!(clamp_size(1280, 0), (1280, 1));
    }

    #[test]
    fn fake_records_download_calls() {
        let mut e = FakeEngine::default();
        let p = e.create_page("x", (1, 1), 1.0);
        e.download_action(7, DownloadAction::Pause);
        e.start_download(p, "http://x/a");
        assert!(e.calls.iter().any(|c| c == "download 7 Pause"), "{:?}", e.calls);
        assert!(e.calls.iter().any(|c| c == "start_download http://x/a"), "{:?}", e.calls);
    }

    #[test]
    fn exit_fullscreen_is_recorded() {
        let mut e = FakeEngine::default();
        let p = e.create_page("x", (1, 1), 1.0);
        e.exit_fullscreen(p);
        assert!(e.calls.iter().any(|c| c == "exit_fullscreen"));
    }

    #[test]
    fn cancel_drag_is_recorded_without_events() {
        let mut e = FakeEngine::default();
        let p = e.create_page("x", (1, 1), 1.0);
        e.drain_events();
        e.cancel_drag(p);
        assert!(e.calls.iter().any(|c| c == "cancel_drag"));
        assert!(e.drain_events().is_empty(), "끄는 것이 없으면 끝 이벤트도 없다");
    }

    #[test]
    fn invalidate_is_recorded() {
        let mut e = FakeEngine::default();
        let p = e.create_page("x", (1, 1), 1.0);
        e.invalidate(p);
        assert!(e.calls.iter().any(|c| c == "invalidate"));
    }

    #[test]
    fn events_drain_once() {
        let mut e = FakeEngine::default();
        let p = e.create_page("x", (1, 1), 1.0);
        e.push_event(p, PageEvent::TitleChanged("t".into()));
        assert_eq!(e.drain_events().len(), 1);
        assert!(e.drain_events().is_empty());
    }

    #[test]
    fn eval_tickets_are_unique_and_resolve() {
        let mut e = FakeEngine::default();
        let p = e.create_page("x", (1, 1), 1.0);
        let t1 = e.eval(p, "1");
        let t2 = e.eval(p, "2");
        assert_ne!(t1, t2);
        e.resolve_eval(t2, Ok(serde_json::json!(2)));
        let r = e.drain_evals();
        assert_eq!(r, vec![(t2, Ok(serde_json::json!(2)))]);
    }

    #[test]
    fn calls_are_recorded_in_order() {
        let mut e = FakeEngine::default();
        let p = e.create_page("a", (1, 1), 1.0);
        e.load(p, "b");
        e.back(p);
        assert_eq!(e.calls, vec!["create a", "load b", "back"]);
    }
}
