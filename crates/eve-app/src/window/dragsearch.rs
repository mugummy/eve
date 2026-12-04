//! 끌어서 검색: 엔진이 알린 페이지 안 끌기를 따라가며 마우스 옆 칩을 보이고, 받는 곳 없이 놓으면 새 탭에서 검색·열기.

use eve_engine::{Engine, PageEvent, PageId};
use url::Url;
use winit::dpi::PhysicalPosition;

use super::Browser;
use crate::drag_search::{self, DragAct};

/// 끄는 중인 것
pub(super) struct DragNow {
    page: PageId,
    hint: Option<String>,
    accepts: bool,
    start: PhysicalPosition<f64>,
}

impl Browser {
    /// 끌기 소식 하나 (끌기 소식이 아니면 false)
    pub(super) fn on_drag_event(&mut self, page: PageId, ev: &PageEvent) -> bool {
        match ev {
            PageEvent::DragStarted { text, link } => {
                let hint = drag_search::hint(text, link.as_deref());
                self.drag_now = Some(DragNow { page, hint, accepts: false, start: self.cursor_pos });
            }
            PageEvent::DragAccept(a) => {
                if let Some(d) = self.drag_now.as_mut() {
                    d.accepts = *a;
                }
                self.update_drag_hint();
            }
            PageEvent::DragEnded { text, link, accepted, moved, canceled } => {
                self.drag_now = None;
                self.drag_hint = None;
                if *accepted || *canceled || !self.drag_search {
                    return true;
                }
                match drag_search::action(text, link.as_deref(), *moved) {
                    Some(DragAct::Search(q)) => {
                        if let Ok(u) = Url::parse(&eve_engine::search_url(&q)) {
                            self.new_tab(u);
                        }
                    }
                    Some(DragAct::Open(u)) => self.new_tab(u),
                    None => {}
                }
            }
            _ => return false,
        }
        self.window.request_redraw();
        true
    }

    /// 마우스가 움직일 때: 받는 곳이 없고 충분히 끌었으면 칩을 보인다
    pub(super) fn update_drag_hint(&mut self) {
        let scale = self.window.scale_factor();
        let want = self.drag_now.as_ref().filter(|_| self.drag_search).and_then(|d| {
            let (dx, dy) = (self.cursor_pos.x - d.start.x, self.cursor_pos.y - d.start.y);
            let far = ((dx * dx + dy * dy).sqrt() / scale) as f32 >= drag_search::MIN_MOVE;
            let at = egui::pos2((self.cursor_pos.x / scale) as f32, (self.cursor_pos.y / scale) as f32);
            d.hint.clone().filter(|_| far && !d.accepts).map(|h| (h, at))
        });
        if want != self.drag_hint {
            self.drag_hint = want;
            self.window.request_redraw();
        }
    }

    /// 마우스를 뗐다: 끌던 페이지 밖이면 그 끌기를 아무 데도 놓지 않고 끝낸다
    pub(super) fn drag_released_on(&mut self, target: Option<PageId>) {
        if let Some(d) = &self.drag_now
            && target != Some(d.page)
        {
            let p = d.page;
            self.pages.engine.cancel_drag(p);
        }
    }

    pub(super) fn toggle_drag_search(&mut self) {
        self.drag_search = !self.drag_search;
        self.drag_hint = None;
        self.note = Some((
            if self.drag_search { "끌어서 검색을 켰습니다" } else { "끌어서 검색을 껐습니다" }.into(),
            std::time::Instant::now(),
        ));
        self.window.request_redraw();
    }
}
