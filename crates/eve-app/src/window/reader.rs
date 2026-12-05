//! 읽기 도구: 읽기 모드 (설계 18).
//!
//! - 켜고 끄기는 페이지 안 JS(`reader::READER_JS`)가 한다. 앱은 어느 탭이 읽기 모드인지(`reading`)만 기억한다
//! - 신호는 앱이 읽기 모드를 부탁한 탭(`reader_asked`)이거나 이미 읽기 모드인 탭에서만 받는다

use std::sync::atomic::Ordering;
use std::time::Instant;

use eve_ai::read::{Summary, Translation};
use eve_ai::{AiError, Message, Stop};
use eve_ui::Command;
use eve_ui::translate::TranslateView;

use super::Browser;
use super::agent::{Job, JobMsg, Slot, js_slot, spawn_chat};
use crate::reader::{self, PickAct, ReadSignal};
use crate::tabs::TabId;

/// AI 요약 진행
pub(super) enum SumJob {
    /// 본문 글을 읽는 중
    Reading { tab: TabId, slot: Slot },
    /// AI가 요약하는 중
    Working { tab: TabId, job: Job },
}

/// AI 번역 진행
pub(super) enum TrJob {
    /// 페이지에서 글을 받는 중 (`page`: 페이지 번역, 아니면 고른 글)
    Collecting { tab: TabId, slot: Slot, page: bool },
    /// AI가 옮기는 중. `idx`: 보낸 조각의 자리, `n`: 모은 조각 수, `source`: 고른 글
    Working { tab: TabId, job: Job, page: bool, idx: Vec<usize>, n: usize, source: String },
}

impl TrJob {
    fn tab(&self) -> TabId {
        match self {
            TrJob::Collecting { tab, .. } | TrJob::Working { tab, .. } => *tab,
        }
    }
}

impl SumJob {
    fn tab(&self) -> TabId {
        match self {
            SumJob::Reading { tab, .. } | SumJob::Working { tab, .. } => *tab,
        }
    }
}

impl Browser {
    /// 글자 고르기 칩을 켜고 끈다. 열려 있는 웹 페이지에도 바로 적용한다
    pub(super) fn toggle_pick_chip(&mut self) {
        self.pick_chip = !self.pick_chip;
        let js = if self.pick_chip { reader::PICK_JS } else { reader::PICK_OFF_JS };
        let pages: Vec<_> =
            self.tabs.iter().filter(|t| t.url.starts_with("http")).filter_map(|t| self.pages.page(t.id)).collect();
        for p in pages {
            self.run_js(Some(p), js);
        }
    }

    /// 칩에서 누른 동작. 지금 보는 탭에서, 칩이 켜져 있을 때만, 0.5초에 한 번만 받는다
    pub(super) fn pick_signal(&mut self, tab: TabId, act: PickAct, text: String) {
        if !self.pick_chip || self.tabs.get(self.active).map(|t| t.id) != Some(tab) {
            return;
        }
        let now = Instant::now();
        if self.pick_last.is_some_and(|t| now.duration_since(t).as_millis() < 500) {
            return;
        }
        self.pick_last = Some(now);
        match act {
            PickAct::Search => {
                if let Ok(u) = url::Url::parse(&eve_engine::search_url(&text)) {
                    self.new_tab(u);
                }
            }
            PickAct::Ask => {
                self.chrome.ai.ask_about(&text);
                self.focus_page(self.active_page(), false);
                self.window.request_redraw();
            }
            PickAct::Translate => self.translate_pick(tab, text),
            PickAct::Note => {
                if self.add_note(&format!("«{}»", text.trim())) {
                    self.note = Some(("메모에 넣었습니다".into(), Instant::now()));
                }
            }
        }
    }

    /// 칩에서 고른 글을 번역한다
    fn translate_pick(&mut self, tab: TabId, text: String) {
        if self.translate_blocked(tab, false) {
            return;
        }
        self.translate_send(tab, false, vec![text]);
    }

    /// AI를 부르기 전에 막는다: OS 엔진 탭·웹 페이지 아님·AI 금지 사이트·연결 없음·이미 번역 중. 막았으면 true
    fn translate_blocked(&mut self, tab: TabId, page: bool) -> bool {
        let Some(t) = self.tabs.iter().find(|t| t.id == tab) else { return true };
        let why = if t.os_live {
            Some("OS 엔진 탭에서는 번역을 쓸 수 없습니다")
        } else if !t.url.starts_with("http") {
            Some("웹 페이지에서만 번역을 쓸 수 있습니다")
        } else if self.tr.is_some() {
            Some("이미 번역하는 중입니다")
        } else {
            let url = t.url.clone();
            reader::ai_block(self.ai.perms.site_blocked(&url), self.ai_configured())
        };
        let Some(why) = why else { return false };
        // 이미 번역 중이면 진행 카드를 그대로 두고 알림만 (카드를 바꾸면 그 "닫기"가 진행 중인 번역을 멈춘다)
        if page || self.tr.is_some() {
            self.reader_note(why);
        } else {
            self.tr_card = Some((tab, TranslateView::Failed(why.into())));
            self.window.request_redraw();
        }
        true
    }

    /// 지금 탭에서 번역을 시작한다 (페이지의 보이는 글, 또는 고른 글)
    fn translate_start(&mut self, page: bool) {
        let Some(tab) = self.tabs.get(self.active).map(|t| t.id) else { return };
        if self.translate_blocked(tab, page) {
            return;
        }
        let js = if page { reader::COLLECT_TEXT_JS } else { reader::SELECTION_TEXT_JS };
        let slot = js_slot(&mut self.pages, tab, js);
        self.tr = Some(TrJob::Collecting { tab, slot, page });
        self.tr_card = Some((tab, TranslateView::Working));
        self.window.request_redraw();
    }

    /// 조각을 AI에 보낸다 (개인정보 가리기를 켰으면 가려질 조각은 빼고)
    fn translate_send(&mut self, tab: TabId, page: bool, pieces: Vec<String>) {
        let (idx, send) = reader::split_private(&pieces, self.ai.perms.mask_private);
        if send.is_empty() {
            let why = if pieces.is_empty() {
                "번역할 글이 없습니다"
            } else {
                "개인정보가 든 글이라 보내지 않았습니다"
            };
            return self.translate_fail(tab, page, why);
        }
        let source = if page { String::new() } else { pieces.join(" ") };
        let body = serde_json::to_string(&send).unwrap_or_default();
        let job = spawn_chat(
            self.ai.cfg.clone(),
            self.ai_key(),
            eve_ai::read::TRANSLATE_SYSTEM,
            vec![eve_ai::read::translate_tool()],
            vec![Message::user(format!("글 조각 {}개:\n{body}", send.len()))],
            self.egui_ctx.clone(),
        );
        self.tr = Some(TrJob::Working { tab, job, page, idx, n: pieces.len(), source });
        self.tr_card = Some((tab, TranslateView::Working));
        self.window.request_redraw();
    }

    fn translate_fail(&mut self, tab: TabId, page: bool, why: &str) {
        self.tr = None;
        if page {
            self.tr_card = None;
            self.reader_note(why);
        } else {
            self.tr_card = Some((tab, TranslateView::Failed(why.into())));
        }
        self.window.request_redraw();
    }

    /// 번역을 멈추고 카드를 닫는다
    pub(super) fn translate_close(&mut self) {
        if let Some(TrJob::Working { job, .. }) = self.tr.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.tr_card = None;
        self.window.request_redraw();
    }

    /// 매 프레임: 글을 받으면 AI에 보내고, 번역을 받으면 페이지에 넣거나 카드에 보인다
    fn translate_tick(&mut self) {
        match &self.tr {
            Some(TrJob::Collecting { tab, slot, page }) => {
                let (tab, page) = (*tab, *page);
                let Some(got) = slot.borrow_mut().take() else { return };
                let got = got.unwrap_or_default();
                let pieces = if page {
                    reader::pieces_for_ai(&got)
                } else {
                    let t: String = got.trim().chars().take(reader::MAX_PICK).collect();
                    if t.is_empty() { vec![] } else { vec![t] }
                };
                if pieces.is_empty() {
                    let why =
                        if page { "번역할 글이 없습니다" } else { "먼저 번역할 글을 고르세요" };
                    return self.translate_fail(tab, page, why);
                }
                self.translate_send(tab, page, pieces);
            }
            Some(TrJob::Working { job, .. }) => {
                let mut done = None;
                while let Ok(m) = job.rx.try_recv() {
                    if let JobMsg::Done(r) = m {
                        done = Some(r);
                    }
                }
                let Some(r) = done else { return };
                let Some(TrJob::Working { tab, page, idx, n, source, .. }) = self.tr.take() else { return };
                let items = match r {
                    Ok(reply) if matches!(reply.stop, Stop::Refusal(_)) => {
                        Err("AI가 이 글은 번역하지 않았습니다".into())
                    }
                    Ok(reply) => Translation::from_message(&reply.message, idx.len()).map(|t| t.items),
                    Err(AiError::Cancelled) => return,
                    Err(e) => Err(format!("번역하지 못했습니다: {e}")),
                };
                match items {
                    Err(e) => self.translate_fail(tab, page, &e),
                    Ok(items) if page => {
                        let all = reader::spread(&idx, items, n);
                        let p = self.pages.page(tab);
                        self.run_js(p, &reader::apply_translation_js(&all));
                        self.translated.insert(tab);
                        self.tr_card = None;
                        self.reader_note("번역했습니다 · 팔레트의 \"번역 원래대로\"로 되돌립니다");
                    }
                    Ok(items) => {
                        let text = items.into_iter().next().unwrap_or_default();
                        let view = if text.trim().is_empty() {
                            TranslateView::Failed("AI가 번역하지 않았습니다".into())
                        } else {
                            TranslateView::Done { source, text: text.trim().to_string() }
                        };
                        self.tr_card = Some((tab, view));
                    }
                }
                self.window.request_redraw();
            }
            None => {}
        }
    }

    /// 지금 탭의 번역 카드
    pub(super) fn tr_view(&self) -> Option<TranslateView> {
        let id = self.tabs.get(self.active)?.id;
        self.tr_card.as_ref().filter(|(t, _)| *t == id).map(|(_, v)| v.clone())
    }

    /// 페이지 번역을 원래대로
    fn translate_restore(&mut self) {
        let Some(id) = self.tabs.get(self.active).map(|t| t.id) else { return };
        if self.translated.remove(&id) {
            let p = self.pages.page(id);
            self.run_js(p, reader::RESTORE_JS);
        }
    }

    fn reader_note(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), Instant::now()));
        self.window.request_redraw();
    }

    /// 읽기 도구 명령. 처리했으면 true
    pub(super) fn reader_command(&mut self, c: &Command) -> bool {
        match c {
            Command::ToggleReader => self.toggle_reader(),
            Command::ReadAloud => self.speak_start(),
            Command::ReadAloudStop => self.speak_stop(),
            Command::TranslatePage => self.translate_start(true),
            Command::TranslateSelection => self.translate_start(false),
            Command::TranslateRestore => self.translate_restore(),
            Command::TranslateClose => self.translate_close(),
            Command::TranslateCopy => {
                if let Some(TranslateView::Done { text, .. }) = self.tr_view() {
                    self.egui_ctx.copy_text(text);
                    self.reader_note("번역을 복사했습니다");
                }
            }
            Command::AiSummarize => {
                if self.active_reading() {
                    let id = self.tabs[self.active].id;
                    self.start_summary(id);
                } else {
                    let id = self.tabs.get(self.active).map(|t| t.id);
                    self.toggle_reader();
                    if let Some(id) = id.filter(|id| self.reader_asked.contains(id)) {
                        self.summary_after_open.insert(id);
                    }
                }
            }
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
        self.summary_after_open.remove(&tab);
        self.summary_stop(tab);
        // 새 페이지에는 번역이 없다. 이 탭의 번역 일·카드도 그친다
        self.translated.remove(&tab);
        if self.tr.as_ref().is_some_and(|j| j.tab() == tab) {
            self.translate_close();
        } else if self.tr_card.as_ref().is_some_and(|(t, _)| *t == tab) {
            self.tr_card = None;
        }
        if self.speaking == Some(tab) {
            // 페이지가 바뀌면 크롬 엔진이 음성을 멈춘다
            self.speaking = None;
        }
    }

    fn speak_start(&mut self) {
        let Some(t) = self.tabs.get(self.active) else { return };
        if t.os_live {
            return self.reader_note("OS 엔진 탭에서는 소리 내어 읽기를 쓸 수 없습니다");
        }
        let id = t.id;
        let Some(p) = self.active_page() else { return };
        self.speak_stop();
        self.run_js(Some(p), reader::SPEAK_JS);
        self.speaking = Some(id);
        self.window.request_redraw();
    }

    /// 소리 내어 읽기를 멈춘다 (읽는 중이 아니면 아무 일도 없다). 탭 전환·이동·읽기 모드 닫기에서도 부른다
    pub(super) fn speak_stop(&mut self) {
        if let Some(id) = self.speaking.take() {
            if let Some(p) = self.pages.page(id) {
                self.run_js(Some(p), reader::SPEAK_STOP_JS);
            }
            self.window.request_redraw();
        }
    }

    /// 지금 탭에서 읽는 중인가
    pub(super) fn active_speaking(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| self.speaking == Some(t.id))
    }

    /// 그 탭의 요약을 멈춘다
    fn summary_stop(&mut self, tab: TabId) {
        if self.summary.as_ref().is_some_and(|j| j.tab() == tab)
            && let Some(SumJob::Working { job, .. }) = self.summary.take()
        {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// 읽기 모드인 탭의 본문을 AI로 요약해 덮개 맨 위에 넣는다
    fn start_summary(&mut self, tab: TabId) {
        if self.summary.is_some() {
            return;
        }
        let Some(p) = self.pages.page(tab) else { return };
        let url = self.tab_mut(tab).map(|t| t.url.clone()).unwrap_or_default();
        if let Some(why) = reader::ai_block(self.ai.perms.site_blocked(&url), self.ai_configured()) {
            return self.run_js(Some(p), &reader::summary_js(why, &[]));
        }
        self.run_js(Some(p), &reader::summary_js("요약하는 중…", &[]));
        let slot = js_slot(&mut self.pages, tab, reader::ARTICLE_TEXT_JS);
        self.summary = Some(SumJob::Reading { tab, slot });
    }

    /// 매 프레임: 본문을 받으면 AI에 보내고, 답을 받으면 덮개에 넣는다
    pub(super) fn reader_tick(&mut self) {
        self.translate_tick();
        let next = match &self.summary {
            Some(SumJob::Reading { tab, slot }) => {
                let tab = *tab;
                let Some(got) = slot.borrow_mut().take() else { return };
                let text = got.map(|t| reader::article_for_ai(&t)).unwrap_or_default();
                if text.is_empty() {
                    self.summary = None;
                    let p = self.pages.page(tab);
                    return self.run_js(p, &reader::summary_js("요약할 글이 없습니다", &[]));
                }
                let text = if self.ai.perms.mask_private { eve_ai::perm::mask_private(&text) } else { text };
                let title = self.tab_mut(tab).map(|t| t.title.clone()).unwrap_or_default();
                let job = spawn_chat(
                    self.ai.cfg.clone(),
                    self.ai_key(),
                    eve_ai::read::SUMMARY_SYSTEM,
                    vec![eve_ai::read::summary_tool()],
                    vec![Message::user(format!("제목: {title}\n\n글:\n{text}"))],
                    self.egui_ctx.clone(),
                );
                Some(SumJob::Working { tab, job })
            }
            Some(SumJob::Working { tab, job }) => {
                let tab = *tab;
                let mut done = None;
                while let Ok(m) = job.rx.try_recv() {
                    if let JobMsg::Done(r) = m {
                        done = Some(r);
                    }
                }
                let Some(r) = done else { return };
                let js = match r {
                    Ok(reply) if matches!(reply.stop, Stop::Refusal(_)) => {
                        reader::summary_js("AI가 이 글은 요약하지 않았습니다", &[])
                    }
                    Ok(reply) => match Summary::from_message(&reply.message) {
                        Ok(s) => reader::summary_js("AI 요약", &s.points),
                        Err(e) => reader::summary_js(&e, &[]),
                    },
                    Err(AiError::Cancelled) => return self.summary = None,
                    Err(e) => reader::summary_js(&format!("요약하지 못했습니다: {e}"), &[]),
                };
                let p = self.pages.page(tab);
                self.run_js(p, &js);
                None
            }
            None => return,
        };
        self.summary = next;
        self.window.request_redraw();
    }

    pub(super) fn reader_signal(&mut self, tab: TabId, sig: ReadSignal) {
        let asked = self.reader_asked.remove(&tab);
        if !asked {
            self.summary_after_open.remove(&tab);
        }
        let open = self.reading.contains(&tab);
        match sig {
            ReadSignal::None if asked => self.reader_note("읽기 모드로 볼 글을 찾지 못했습니다"),
            ReadSignal::Open if asked => {
                self.reading.insert(tab);
                if self.summary_after_open.remove(&tab) {
                    self.start_summary(tab);
                }
            }
            ReadSignal::Close if open => {
                self.reading.remove(&tab);
                self.summary_stop(tab);
                if self.speaking == Some(tab) {
                    self.speak_stop();
                }
            }
            ReadSignal::Summary if open => self.start_summary(tab),
            ReadSignal::Speak if open => {
                if self.speaking == Some(tab) {
                    self.speak_stop();
                } else if self.tabs.get(self.active).is_some_and(|t| t.id == tab) {
                    self.speak_start();
                }
            }
            ReadSignal::SpeakEnd if self.speaking == Some(tab) => self.speaking = None,
            ReadSignal::NoVoice if self.speaking == Some(tab) => {
                self.speaking = None;
                self.reader_note("이 컴퓨터에 쓸 수 있는 음성이 없습니다");
            }
            _ => {}
        }
        self.window.request_redraw();
    }
}
