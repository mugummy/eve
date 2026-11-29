//! 업데이트 확인·설치와 알림 카드 (`docs/phase6.md`).
//!
//! - 켜면 하루 한 번 뒤에서 최신 릴리스를 확인한다. 새 버전이면 오른쪽 아래 카드
//! - 설치: 뒤에서 받고(서명·해시 확인) 설치를 시작한다. Windows는 Eve를 끄고 설치 프로그램이 다시 켠다
//! - 같은 카드에 "Eve 정보"와 오류도 보여 준다

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use eve_ui::{Command, InfoButton, InfoCard};
use eve_update::{InstallerKind, Release, Version};

use super::{Browser, Flow};

const DAY: u64 = 24 * 3600;

type CheckResult = Result<Option<Release>, String>;

/// 업데이트 상태
#[derive(Default)]
pub(super) struct Updater {
    pub check: bool,
    pub last: u64,
    pub skip: String,
    /// 지금 보이는 카드
    pub card: Option<InfoCard>,
    /// 알려 준 새 버전
    release: Option<Release>,
    /// 확인 결과를 받을 곳과, 사용자가 직접 누른 확인인지
    checking: Option<(Receiver<CheckResult>, bool)>,
    downloading: Option<Receiver<Result<std::path::PathBuf, String>>>,
}

fn btn(label: &str, command: Command, primary: bool) -> InfoButton {
    InfoButton { label: label.into(), command, primary }
}

/// 확인할 주소 (시험용으로 `EVE_UPDATE_URL`로 바꿀 수 있다)
fn latest_url() -> String {
    std::env::var("EVE_UPDATE_URL").unwrap_or_else(|_| eve_update::LATEST_URL.to_string())
}

impl Updater {
    pub fn new(check: bool, last: u64, skip: String) -> Updater {
        Updater { check, last, skip, ..Default::default() }
    }

    fn release_card(&self, r: &Release) -> InfoCard {
        let summary = r.summary();
        let body = format!(
            "지금 버전 {}{}",
            Version::current(),
            if summary.is_empty() { String::new() } else { format!(" · {summary}") }
        );
        let first = if eve_update::can_install() {
            btn("설치", Command::UpdateInstall, true)
        } else {
            btn("받으러 가기", Command::UpdateNotes, true)
        };
        InfoCard {
            title: format!("새 버전: Eve {}", r.version),
            body,
            buttons: vec![
                first,
                btn("바뀐 점", Command::UpdateNotes, false),
                btn("건너뛰기", Command::UpdateSkip, false),
            ],
            busy: false,
        }
    }
}

impl Browser {
    /// 시작할 때: 하루가 지났으면 뒤에서 확인
    pub(super) fn update_on_start(&mut self) {
        if self.upd.check && super::unix_now().saturating_sub(self.upd.last) > DAY {
            self.update_check(false);
        }
    }

    /// 확인을 시작한다. `manual`이면 결과(최신임·실패)도 카드로 알린다
    fn update_check(&mut self, manual: bool) {
        if self.upd.checking.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let repaint = self.egui.egui_ctx.clone();
        let url = latest_url();
        std::thread::Builder::new()
            .name("eve-update-check".into())
            .spawn(move || {
                let _ = tx.send(eve_update::check(&url, Version::current()));
                repaint.request_repaint();
            })
            .ok();
        self.upd.checking = Some((rx, manual));
        if manual {
            self.upd.card = Some(InfoCard {
                title: "업데이트 확인 중…".into(),
                body: format!("지금 버전 {}", Version::current()),
                buttons: vec![],
                busy: true,
            });
        }
    }

    /// 매 프레임: 확인·받기 결과. Eve를 꺼야 하면 `Flow::Exit`
    pub(super) fn update_tick(&mut self) -> Flow {
        if let Some((rx, manual)) = &self.upd.checking
            && let Ok(r) = rx.try_recv()
        {
            let manual = *manual;
            self.upd.checking = None;
            self.upd.last = super::unix_now();
            match r {
                Ok(Some(rel)) if manual || rel.version.to_string() != self.upd.skip => {
                    self.upd.card = Some(self.upd.release_card(&rel));
                    self.upd.release = Some(rel);
                }
                Ok(_) if manual => {
                    self.upd.card = Some(InfoCard {
                        title: "최신 버전입니다".into(),
                        body: format!("Eve {}", Version::current()),
                        buttons: vec![],
                        busy: false,
                    });
                }
                Err(e) if manual => {
                    self.upd.card = Some(InfoCard {
                        title: "업데이트를 확인하지 못했습니다".into(),
                        body: e,
                        buttons: vec![btn("다시", Command::UpdateCheckNow, false)],
                        busy: false,
                    });
                }
                _ => {}
            }
        }
        if let Some(rx) = &self.upd.downloading
            && let Ok(r) = rx.try_recv()
        {
            self.upd.downloading = None;
            match r.and_then(|path| {
                let kind = eve_update::installer_kind().ok_or("이 OS는 자동 설치를 하지 않습니다")?;
                eve_update::launch(&path, kind).map(|_| kind)
            }) {
                Ok(InstallerKind::WindowsSetup) => {
                    // 설치 프로그램이 Eve를 바꾸고 다시 켠다
                    self.save();
                    return Flow::Exit;
                }
                Ok(InstallerKind::MacDmg) => {
                    self.upd.card = Some(InfoCard {
                        title: "새 Eve를 열었습니다".into(),
                        body: "열린 창에서 Eve를 응용 프로그램 폴더로 옮긴 뒤 Eve를 다시 켜 주세요.".into(),
                        buttons: vec![],
                        busy: false,
                    });
                }
                Err(e) => {
                    self.upd.card = Some(InfoCard {
                        title: "업데이트를 설치하지 못했습니다".into(),
                        body: e,
                        buttons: vec![btn("받으러 가기", Command::UpdateNotes, false)],
                        busy: false,
                    });
                }
            }
        }
        Flow::Continue
    }

    /// 업데이트·정보 명령. 처리했으면 true
    pub(super) fn update_command(&mut self, c: &Command) -> bool {
        match c {
            Command::UpdateCheckNow => self.update_check(true),
            Command::UpdateNotes => {
                let page = self
                    .upd
                    .release
                    .as_ref()
                    .map(|r| r.page.clone())
                    .unwrap_or_else(|| "https://github.com/mugummy/eve/releases".into());
                self.upd.card = None;
                self.open_url(&page);
            }
            Command::UpdateSkip => {
                if let Some(r) = &self.upd.release {
                    self.upd.skip = r.version.to_string();
                }
                self.upd.card = None;
            }
            Command::InfoClose => self.upd.card = None,
            Command::ToggleUpdateCheck => {
                self.upd.check = !self.upd.check;
                self.about();
            }
            Command::ShowAbout => self.about(),
            Command::OpenUrl(u) => self.open_url(u),
            Command::UpdateInstall => self.update_install(),
            _ => return false,
        }
        self.window.request_redraw();
        true
    }

    fn update_install(&mut self) {
        let (Some(rel), Some(kind), Some(pk)) =
            (self.upd.release.clone(), eve_update::installer_kind(), eve_update::public_key())
        else {
            return;
        };
        if self.upd.downloading.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let repaint = self.egui.egui_ctx.clone();
        let dir = std::env::temp_dir().join("eve-update");
        std::thread::Builder::new()
            .name("eve-update-download".into())
            .spawn(move || {
                let _ = tx.send(eve_update::download_verified(&rel, kind, &dir, &pk));
                repaint.request_repaint_after(Duration::ZERO);
            })
            .ok();
        self.upd.downloading = Some(rx);
        if let Some(card) = self.upd.card.as_mut() {
            card.title = "받는 중…".into();
            card.body = "받은 뒤 서명과 SHA-256을 확인하고 설치를 시작합니다".into();
            card.busy = true;
        }
    }

    fn about(&mut self) {
        let auto = if self.upd.check { "켜짐" } else { "꺼짐" };
        self.upd.card = Some(InfoCard {
            title: format!("Eve {}", Version::current()),
            body: format!(
                "Servo로 만든 가벼운 브라우저 · MPL-2.0\n사용한 라이브러리의 라이선스는 THIRD_PARTY 목록에 있습니다\n자동 업데이트 확인: {auto}"
            ),
            buttons: vec![
                btn("업데이트 확인", Command::UpdateCheckNow, true),
                btn(
                    if self.upd.check { "자동 확인 끄기" } else { "자동 확인 켜기" },
                    Command::ToggleUpdateCheck,
                    false,
                ),
                btn(
                    "라이선스",
                    Command::OpenUrl("https://github.com/mugummy/eve/blob/main/docs/THIRD_PARTY.md".into()),
                    false,
                ),
            ],
            busy: false,
        });
    }

    fn open_url(&mut self, url: &str) {
        if let Ok(u) = url::Url::parse(url) {
            self.new_tab(u);
        }
    }
}
