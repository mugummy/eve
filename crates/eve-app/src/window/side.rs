//! 옆 패널의 웹 패널: 탭 목록 밖의 엔진 페이지 하나(`PANEL_TAB`)를 패널 안에 그린다.
//! 웹 패널 칩을 고르면 열고, 다른 칩·닫기·빼기면 닫아 메모리를 돌려준다.

use std::time::Instant;

use eve_engine::{Engine, PageId};
use eve_ui::side::SidePane;
use url::Url;

use super::{Browser, PANEL_TAB};

/// 키보드가 갈 페이지: Peek가 열려 있으면 Peek, 웹 패널을 눌렀으면 웹 패널, 아니면 지금 탭
pub(super) fn key_target(
    panel_focus: bool,
    panel: Option<PageId>,
    peek: Option<PageId>,
    active: Option<PageId>,
) -> Option<PageId> {
    peek.or(if panel_focus { panel } else { None }).or(active)
}

/// 웹 패널 i번을 뺀 뒤 k번 패널의 새 번호 (뺀 그 패널이면 None)
pub(super) fn after_unpin(k: usize, i: usize) -> Option<usize> {
    match k.cmp(&i) {
        std::cmp::Ordering::Less => Some(k),
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Greater => Some(k - 1),
    }
}

impl Browser {
    /// 웹 패널 페이지를 옆 패널 상태에 맞춘다 (그리기 전에 부른다)
    pub(super) fn sync_side_page(&mut self) {
        let want = match self.chrome.ai.pane {
            SidePane::Web(k) if self.chrome.ai.open => self.web_panels.get(k).map(|w| (k, w.url.clone())),
            _ => None,
        };
        match (&self.side_page, want) {
            (Some((k, _)), Some((w, _))) if *k == w => {}
            (cur, want) => {
                if cur.is_some() {
                    self.close_page_of(PANEL_TAB);
                    self.side_page = None;
                    self.panel_focus = false;
                }
                if let Some((k, url)) = want {
                    let p = self.open_page(PANEL_TAB, &url);
                    self.side_page = Some((k, p));
                }
            }
        }
    }

    /// 웹 패널 페이지 (열려 있으면)
    pub(super) fn side_page_id(&self) -> Option<PageId> {
        self.side_page.map(|(_, p)| p)
    }

    pub(super) fn side_back(&mut self) {
        if let Some(p) = self.side_page_id() {
            self.pages.engine.back(p);
        }
    }

    pub(super) fn side_reload(&mut self) {
        if let Some(p) = self.side_page_id() {
            self.pages.engine.reload(p);
        }
    }

    /// 웹 패널의 지금 주소를 새 탭으로
    pub(super) fn side_to_tab(&mut self) {
        let url = self.side_page_id().and_then(|p| self.page_url(p));
        match url.and_then(|u| Url::parse(&u).ok()) {
            Some(u) => self.new_tab(u),
            None => self.note = Some(("웹 패널 주소를 열 수 없습니다".into(), Instant::now())),
        }
    }

    /// 웹 패널 페이지의 제목이 바뀌면 칩 제목도 (처음 고정할 때 제목이 비어 있던 경우)
    pub(super) fn side_title(&mut self) {
        let Some((k, _)) = self.side_page else { return };
        let Some(title) = self.pages.state(PANEL_TAB).map(|s| s.title.trim().to_string()) else { return };
        if let Some(w) = self.web_panels.get_mut(k)
            && w.title.is_empty()
            && !title.is_empty()
        {
            w.title = title.chars().take(60).collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpin_shifts_later_panels_and_closes_the_removed_one() {
        assert_eq!(after_unpin(3, 1), Some(2), "뒤의 패널은 한 칸 앞으로 (다시 불러오지 않게)");
        assert_eq!(after_unpin(0, 1), Some(0), "앞의 패널은 그대로");
        assert_eq!(after_unpin(1, 1), None, "뺀 패널을 보고 있었으면 닫는다");
    }

    #[test]
    fn keys_go_to_peek_then_clicked_panel_then_tab() {
        let (panel, peek, tab) = (Some(PageId(1)), Some(PageId(2)), Some(PageId(3)));
        assert_eq!(key_target(true, panel, peek, tab), peek, "Peek가 먼저");
        assert_eq!(key_target(true, panel, None, tab), panel, "웹 패널을 눌렀으면 웹 패널");
        assert_eq!(key_target(false, panel, None, tab), tab, "페이지를 다시 누르면 지금 탭");
        assert_eq!(key_target(true, None, None, tab), tab, "웹 패널이 닫혔으면 지금 탭");
    }
}
