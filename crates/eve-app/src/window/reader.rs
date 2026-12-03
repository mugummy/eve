//! 읽기 도구: 읽기 모드 (설계 18).
//!
//! - 켜고 끄기는 페이지 안 JS(`reader::READER_JS`)가 한다. 앱은 어느 탭이 읽기 모드인지(`reading`)만 기억한다
//! - 신호는 앱이 읽기 모드를 부탁한 탭(`reader_asked`)이거나 이미 읽기 모드인 탭에서만 받는다

use std::time::Instant;

use eve_ui::Command;

use super::Browser;
use crate::reader::{self, ReadSignal};
use crate::tabs::TabId;

impl Browser {
    fn reader_note(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), Instant::now()));
        self.window.request_redraw();
    }

    /// 읽기 도구 명령. 처리했으면 true
    pub(super) fn reader_command(&mut self, c: &Command) -> bool {
        match c {
            Command::ToggleReader => self.toggle_reader(),
            _ => return false,
        }
        true
    }

    fn toggle_reader(&mut self) {
        let Some(t) = self.tabs.get(self.active) else { return };
        if t.os_live {
            return self.reader_note("OS 엔진 탭에서는 읽기 모드를 쓸 수 없습니다");
        }
        if !t.url.starts_with("http") {
            return self.reader_note("웹 페이지에서만 읽기 모드를 쓸 수 있습니다");
        }
        let id = t.id;
        let Some(p) = self.active_page() else { return };
        self.reader_asked.insert(id);
        self.run_js(Some(p), reader::READER_JS);
        self.focus_page(Some(p), true);
    }

    /// 지금 탭이 읽기 모드인가
    pub(super) fn active_reading(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| self.reading.contains(&t.id))
    }

    /// 페이지가 다른 곳으로 가기 시작했다: 덮개는 사라졌다
    pub(super) fn reader_navigated(&mut self, tab: TabId) {
        self.reading.remove(&tab);
        self.reader_asked.remove(&tab);
    }

    pub(super) fn reader_signal(&mut self, tab: TabId, sig: ReadSignal) {
        let asked = self.reader_asked.remove(&tab);
        let open = self.reading.contains(&tab);
        match sig {
            ReadSignal::None if asked => self.reader_note("읽기 모드로 볼 글을 찾지 못했습니다"),
            ReadSignal::Open if asked => {
                self.reading.insert(tab);
            }
            ReadSignal::Close if open => {
                self.reading.remove(&tab);
            }
            // 요약·소리 내어 읽기는 다음 작업에서 잇는다
            ReadSignal::Summary | ReadSignal::Speak => {}
            _ => {}
        }
        self.window.request_redraw();
    }
}
