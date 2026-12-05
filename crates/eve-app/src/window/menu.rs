//! 메뉴: 페이지 오른쪽 클릭 메뉴를 열고 (`docs/design.md` 24), 메뉴가 시킨 일을 한다.

use eve_engine::{EditCommand, Engine, MenuInfo, MenuMedia, PageId};
use eve_ui::menu::{EditOp, Media, MediaOp, MenuOp, MenuView, PageCtx};
use url::Url;

use super::Browser;
use crate::media::MediaCommand;
use crate::tabs::TabId;

/// 열린 페이지 메뉴
pub(super) struct PageMenu {
    pub page: PageId,
    pub tab: TabId,
    pub view: MenuView,
}

fn media_of(m: MenuMedia) -> Media {
    match m {
        MenuMedia::None => Media::None,
        MenuMedia::Image => Media::Image,
        MenuMedia::Video => Media::Video,
        MenuMedia::Audio => Media::Audio,
    }
}

fn edit_of(e: EditOp) -> EditCommand {
    match e {
        EditOp::Undo => EditCommand::Undo,
        EditOp::Redo => EditCommand::Redo,
        EditOp::Cut => EditCommand::Cut,
        EditOp::Copy => EditCommand::Copy,
        EditOp::Paste => EditCommand::Paste,
        EditOp::SelectAll => EditCommand::SelectAll,
    }
}

fn media_cmd(m: MediaOp) -> MediaCommand {
    match m {
        MediaOp::TogglePlay => MediaCommand::TogglePlay,
        MediaOp::Pip => MediaCommand::TogglePip,
        MediaOp::Faster => MediaCommand::RateStep(0.25),
        MediaOp::Slower => MediaCommand::RateStep(-0.25),
        MediaOp::Louder => MediaCommand::VolumeStep(0.1),
        MediaOp::Quieter => MediaCommand::VolumeStep(-0.1),
    }
}

impl Browser {
    /// 엔진이 알린 오른쪽 클릭: 누른 자리에 메뉴를 연다
    pub(super) fn open_page_menu(&mut self, tab: TabId, page: PageId, info: MenuInfo) {
        let s = self.scale();
        let at = self
            .hits
            .iter()
            .find(|(_, p)| *p == page)
            .map(|(r, _)| r.min + egui::vec2(info.x, info.y))
            .unwrap_or_else(|| egui::pos2(self.cursor_pos.x as f32 / s, self.cursor_pos.y as f32 / s));
        let state = self.pages.state(tab).cloned().unwrap_or_default();
        let is_tab = self.tabs.get(self.active).is_some_and(|t| t.id == tab);
        let os = self.tabs.get(self.active).is_some_and(|t| t.os_live);
        let ctx = PageCtx {
            link: info.link,
            selection: info.selection,
            editable: info.editable,
            media: media_of(info.media),
            src: info.src,
            can_undo: info.can.undo,
            can_redo: info.can.redo,
            can_cut: info.can.cut,
            can_copy: info.can.copy,
            can_paste: info.can.paste,
            can_back: state.can_back,
            can_forward: state.can_forward,
            tab: is_tab,
            web: state.url.starts_with("http") && !os,
            reading: is_tab && self.active_reading(),
            translated: self.translated.contains(&tab),
            page_url: state.url.clone(),
        };
        self.chrome.more_open = false;
        self.page_menu = Some(PageMenu { page, tab, view: MenuView { at, rows: eve_ui::menu::page_rows(&ctx) } });
        // 메뉴가 떠 있는 동안 키보드는 메뉴로 (↑↓·Enter·Esc)
        self.focus_page(Some(page), false);
        self.window.request_redraw();
    }

    /// 메뉴가 시킨 일
    pub(super) fn menu_op(&mut self, op: MenuOp) {
        let target = self.page_menu.as_ref().map(|m| (m.page, m.tab));
        let page = target.map(|t| t.0).or_else(|| self.active_page());
        match op {
            MenuOp::Close => {
                if let Some(m) = self.page_menu.take() {
                    self.focus_page(Some(m.page), true);
                }
            }
            MenuOp::Back => {
                if let Some(p) = page {
                    self.pages.engine.back(p);
                }
            }
            MenuOp::Forward => {
                if let Some(p) = page {
                    self.pages.engine.forward(p);
                }
            }
            MenuOp::Reload => match target {
                Some((p, _)) if Some(p) != self.active_page() => self.pages.engine.reload(p),
                _ => self.reload_active(),
            },
            MenuOp::Edit(e) => {
                if let Some(p) = page {
                    self.pages.engine.edit(p, edit_of(e));
                }
            }
            MenuOp::OpenNewTab(u) => match crate::drag_search::safe_link(Some(&u)) {
                Some(url) => self.new_tab(url),
                None => eprintln!("열 수 없는 주소: {u}"),
            },
            MenuOp::Copy(text) => {
                self.egui_ctx.copy_text(text);
                self.note = Some(("복사했습니다".into(), std::time::Instant::now()));
            }
            MenuOp::Search(q) => {
                let q = crate::drag_search::query(&q);
                if !q.is_empty()
                    && let Ok(u) = Url::parse(&eve_engine::search_url(&q))
                {
                    self.new_tab(u);
                }
            }
            MenuOp::Save(u) => {
                if let Some(p) = page
                    && crate::drag_search::safe_link(Some(&u)).is_some()
                {
                    self.pages.engine.start_download(p, &u);
                }
            }
            MenuOp::Media(m) => {
                let cmd = media_cmd(m);
                match target {
                    // Peek·옆 패널의 영상: 그 페이지에 (화면 속 화면은 지금 탭만)
                    Some((_, tab)) if self.tabs.get(self.active).is_none_or(|t| t.id != tab) => {
                        if let Some(js) = crate::media::script(&cmd) {
                            self.pages.eval(tab, &js, super::Reply::Media);
                        }
                    }
                    _ => self.run_media(cmd),
                }
            }
        }
        self.window.request_redraw();
    }

    /// 탭이 바뀌거나 메뉴의 페이지가 닫히면 메뉴를 닫는다
    pub(super) fn page_menu_gone(&mut self, page: Option<PageId>) {
        if self.page_menu.as_ref().is_some_and(|m| page.is_none_or(|p| p == m.page)) {
            self.page_menu = None;
        }
    }
}
