//! 다운로드: 엔진 소식을 목록에 쌓고, 패널의 명령을 엔진·OS에 전한다 (계획 4).

use std::time::Instant;

use eve_engine::{DownloadAction, Engine, PageEvent, PageId};
use eve_ui::Command;
use eve_ui::downloads::{DlOp, DlStatus, DownloadView, DownloadsView, MAX_ROWS};

use super::{Browser, unix_now};
use crate::downloads::{self, Status};
use crate::{reveal, settings};

fn view_status(s: Status) -> DlStatus {
    match s {
        Status::Running => DlStatus::Running,
        Status::Paused => DlStatus::Paused,
        Status::Done => DlStatus::Done,
        Status::Canceled => DlStatus::Canceled,
        Status::Failed => DlStatus::Failed,
        Status::Interrupted => DlStatus::Interrupted,
    }
}

impl Browser {
    /// 엔진의 다운로드 소식 하나 (탭을 닫은 페이지의 것도 온다)
    pub(super) fn on_download(&mut self, page: PageId, ev: PageEvent) {
        let PageEvent::Download { id, name, url, received, total, speed, state } = ev else { return };
        let shown = name.clone();
        let named = |d: &downloads::Downloads| d.items.iter().any(|it| it.id == Some(id) && !it.name.is_empty());
        let known = named(&self.dl);
        let ended = self.dl.apply(page, id, name, url, received, total, speed, state, unix_now());
        // 받기 시작한 것도 이름을 알게 되면 바로 적어 둔다 (받는 중에 꺼지면 다음 실행에 "중단됨"으로 남아 다시 받을 수 있게).
        // 엔진의 첫 소식에는 이름이 아직 없을 수 있다
        if !known && named(&self.dl) {
            self.save_downloads();
        }
        let Some(end) = ended else { return };
        let name = shown;
        let text = match end {
            Status::Done => format!("받음: {name}"),
            Status::Canceled => format!("취소함: {name}"),
            _ => format!("받지 못함: {name}"),
        };
        self.note = Some((text, Instant::now()));
        if end == Status::Done && !self.chrome.downloads_panel {
            self.dl_unseen = true;
        }
        self.save_downloads();
    }

    fn save_downloads(&self) {
        if let Some(dir) = &self.dir
            && let Err(e) = settings::write(dir, "downloads.txt", &self.dl.to_text())
        {
            eprintln!("다운로드 기록을 저장하지 못했습니다: {e}");
        }
    }

    /// 다운로드 명령이면 처리하고 true
    pub(super) fn download_command(&mut self, c: &Command) -> bool {
        match c {
            Command::ToggleDownloads => {
                self.chrome.downloads_panel = !self.chrome.downloads_panel;
                // 단축키로 열면 키보드를 페이지에서 가져온다 (Esc로 닫을 수 있게)
                if self.chrome.downloads_panel {
                    self.focus_page(self.active_page(), false);
                }
            }
            Command::Download(i, op) => self.download_op(*i, *op),
            Command::ClearDownloads => {
                self.dl.clear_finished();
                self.save_downloads();
            }
            Command::OpenDownloadFolder => {
                let _ = std::fs::create_dir_all(&self.dl_dir);
                if let Err(e) = reveal::open(&self.dl_dir) {
                    self.note = Some((format!("폴더를 열지 못했습니다: {e}"), Instant::now()));
                }
            }
            _ => return false,
        }
        true
    }

    fn download_op(&mut self, i: usize, op: DlOp) {
        let Some(it) = self.dl.items.get(i).cloned() else { return };

        let fail = |what: &str, e: std::io::Error| format!("{what}: {e}");
        let note = match op {
            DlOp::Pause | DlOp::Resume | DlOp::Cancel => {
                let a = match op {
                    DlOp::Pause => DownloadAction::Pause,
                    DlOp::Resume => DownloadAction::Resume,
                    _ => DownloadAction::Cancel,
                };
                if let Some(id) = it.id {
                    self.pages.engine.download_action(id, a);
                }
                None
            }
            DlOp::Retry => {
                // 시작한 페이지가 아직 탭이면 거기서 (쿠키·로그인이 같게), 아니면 지금 탭에서
                let page = it.page.filter(|p| self.pages.tab_of(*p).is_some()).or(self.active_page());
                match page {
                    Some(p) if !it.url.is_empty() => {
                        self.pages.engine.start_download(p, &it.url);
                        self.dl.remove(i);
                        self.save_downloads();
                        None
                    }
                    _ => Some("웹 페이지 탭에서 다시 시도하세요".to_string()),
                }
            }
            DlOp::Open | DlOp::Reveal => match it.path.as_deref().filter(|p| p.exists()) {
                // 실행 파일은 열지 않고 폴더에서 보인다 (패널이 Open을 보내지 않지만 한 번 더 막는다)
                Some(path) if op == DlOp::Open && !downloads::risky(&it.name) => {
                    reveal::open(path).err().map(|e| fail("열지 못했습니다", e))
                }
                Some(path) => reveal::reveal(path).err().map(|e| fail("폴더를 열지 못했습니다", e)),
                None => Some(format!("파일이 없습니다: {}", it.name)),
            },
            DlOp::Remove => {
                self.dl.remove(i);
                self.save_downloads();
                None
            }
        };
        if let Some(n) = note {
            self.note = Some((n, Instant::now()));
        }
    }

    /// 화면에 그릴 다운로드 정보. 파일이 있는지는 패널이 열려 있을 때만 확인한다
    pub(super) fn downloads_view(&mut self) -> DownloadsView {
        let open = self.chrome.downloads_panel;
        if open {
            self.dl_unseen = false;
        }
        let items = self
            .dl
            .items
            .iter()
            .take(MAX_ROWS)
            .map(|it| DownloadView {
                name: it.name.clone(),
                status: view_status(it.status),
                received: it.received,
                total: it.total,
                speed: it.speed,
                eta: downloads::eta_secs(it),
                risky: downloads::risky(&it.name),
                file_exists: !open || it.status != Status::Done || it.path.as_deref().is_some_and(|p| p.exists()),
            })
            .collect();
        DownloadsView {
            items,
            more: self.dl.items.len().saturating_sub(MAX_ROWS),
            progress: self.dl.progress(),
            running: self.dl.running(),
            show_button: self.dl.this_run,
            unseen: self.dl_unseen,
            folder: self.dl_dir.display().to_string(),
        }
    }
}
