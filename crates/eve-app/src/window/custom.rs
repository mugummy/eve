//! 꾸미기: 설정 창의 명령, 테마 파일 내보내기·가져오기, 창에 끌어다 놓은 파일 (계획 5).
//!
//! 바꾸면 바로 적용한다. 저장은 다른 설정과 같이 루프마다 바뀐 것만 쓴다 (`Browser::save`).

use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use eve_theme::ModeChoice;
use eve_ui::info::{InfoButton, InfoCard};
use eve_ui::tokens::{self, Style};
use eve_ui::{Command, SettingsView};

use super::Browser;
use super::input::{Dropped, dropped_file_kind};
use crate::themefile::ThemeFile;

/// 테마 파일로 읽을 최대 크기 (그보다 크면 테마 파일이 아니다)
const MAX_THEME_FILE: u64 = 1024 * 1024;

/// 기본 테마의 견본 색 (강조색). 한 번만 만든다
fn swatches() -> &'static Vec<(String, String, egui::Color32)> {
    static S: OnceLock<Vec<(String, String, egui::Color32)>> = OnceLock::new();
    S.get_or_init(|| {
        eve_ui::wallpaper::BUILTIN
            .iter()
            .map(|(id, ko)| {
                let c = eve_theme::builtin(id).map(|s| eve_theme::generate(&s).accent).map(|c| (c.0, c.1, c.2));
                let (r, g, b) = c.unwrap_or((128, 128, 128));
                (id.to_string(), ko.to_string(), egui::Color32::from_rgb(r, g, b))
            })
            .collect()
    })
}

/// 파일 이름에 쓸 수 없는 글자를 바꾼다
fn file_safe(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let s = s.trim().trim_matches('.').to_string();
    if s.is_empty() { "공간".into() } else { s }
}

impl Browser {
    /// 지금 화면의 디자인 값 (유리는 창 상태를 따른다)
    fn style_now(&self) -> Style {
        Style { glass: self.chrome.glass, ..tokens::style() }
    }

    /// 설정 창에 그릴 값 (닫혀 있으면 None)
    pub(super) fn settings_view(&self) -> Option<SettingsView> {
        let page = self.settings_open?;
        let sp = &self.spaces[self.cur_space];
        Some(SettingsView {
            page,
            theme: sp.theme.clone(),
            themes: swatches().clone(),
            mode: sp.mode,
            accent: sp.accent.map(|a| a as f32),
            hue: sp.hue as f32,
            style: self.style_now(),
            layout: self.chrome.layout,
            sidebar: self.chrome.sidebar_expanded,
            controls_right: self.chrome.controls == eve_ui::ControlsSide::Right,
            focus: self.chrome.focus,
            window_wallpaper: self.window_wallpaper,
            pick_chip: self.pick_chip,
            drag_search: self.drag_search,
            safe_browsing: self.safe_browsing(),
            ai: self.ai.theme_state.clone(),
            ai_ready: self.ai_configured(),
        })
    }

    /// 디자인 값을 바꾼다 (흐림이 바뀌면 `refresh_look`이 배경 흐림을 다시 만든다)
    fn apply_style(&mut self, s: Style) {
        let s = s.clamped();
        if s.glass != self.chrome.glass {
            let _ = self.command(Command::ToggleGlass);
        }
        tokens::set_style(s);
        self.refresh_look();
        self.window.request_redraw();
    }

    fn info(&mut self, title: &str, body: String, folder: bool) {
        let mut buttons = vec![];
        if folder {
            buttons.push(InfoButton {
                label: "폴더에서 보기".into(),
                command: Command::OpenDownloadFolder,
                primary: false,
            });
        }
        buttons.push(InfoButton { label: "확인".into(), command: Command::InfoClose, primary: true });
        self.upd.card = Some(InfoCard { title: title.into(), body, buttons, busy: false });
    }

    /// 지금 공간의 테마를 다운로드 폴더에 `Eve 테마 <공간 이름>.evetheme`로. 만든 파일 경로
    pub(super) fn theme_export(&mut self) -> Option<std::path::PathBuf> {
        let sp = &self.spaces[self.cur_space];
        // AI 테마를 미리 보는 중이어도 보이는 것을 내보낸다
        let t = ThemeFile::from_src(&sp.name, &sp.look_src(), &self.style_now(), self.look_spec);
        let path = self.dl_dir.join(format!("Eve 테마 {}.evetheme", file_safe(&sp.name)));
        let r = std::fs::create_dir_all(&self.dl_dir).and_then(|_| std::fs::write(&path, t.to_text()));
        match r {
            Ok(()) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.info("테마를 저장했습니다", name, true);
                Some(path)
            }
            Err(e) => {
                self.note = Some((format!("테마를 저장하지 못했습니다: {e}"), Instant::now()));
                None
            }
        }
    }

    /// `.evetheme` 파일을 지금 공간에 입힌다 (디자인 값도). 모르는 값은 기본값으로 읽는다
    pub(super) fn theme_import(&mut self, path: &Path) {
        let text = std::fs::metadata(path)
            .and_then(|m| {
                if m.len() > MAX_THEME_FILE {
                    Err(std::io::Error::other("테마 파일이 너무 큽니다"))
                } else {
                    std::fs::read(path)
                }
            })
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        let text = match text {
            Ok(t) => t,
            Err(e) => {
                self.note = Some((format!("테마를 가져오지 못했습니다: {e}"), Instant::now()));
                return;
            }
        };
        let t = ThemeFile::from_text(&text);
        // 미리 보던 AI 테마는 버린다 (가져온 것이 새 모양)
        self.ai.theme_backup = None;
        self.ai.theme_state = eve_ui::AiThemeState::Idle;
        self.spaces[self.cur_space].set_look_src(t.to_src());
        self.apply_style(t.style);
        self.note = Some((format!("테마 '{}'을(를) 입혔습니다", t.name), Instant::now()));
    }

    /// 창에 끌어다 놓은 파일
    pub(super) fn dropped_file(&mut self, path: &Path) {
        match dropped_file_kind(path) {
            Some(Dropped::Theme) => self.theme_import(path),
            Some(Dropped::Wallpaper) => {
                let _ = self.command(Command::WallpaperFile(path.to_string_lossy().into_owned()));
            }
            None => {
                self.note = Some(("테마(.evetheme)나 그림 파일을 놓아 주세요".into(), Instant::now()));
            }
        }
    }

    /// 꾸미기 명령. 처리했으면 true
    pub(super) fn custom_command(&mut self, c: &Command) -> bool {
        match c {
            Command::OpenSettings(p) => {
                let page = p.or(self.settings_open).unwrap_or(self.settings_page);
                self.settings_open = Some(page);
                self.settings_page = page;
                self.chrome.close_address();
                self.focus_page(self.active_page(), false);
            }
            Command::CloseSettings => {
                self.settings_open = None;
                self.focus_page(self.active_page(), true);
            }
            Command::SetStyle(s) => self.apply_style(*s),
            Command::SetMode(m) => {
                self.spaces[self.cur_space].mode = *m;
                self.refresh_look();
            }
            Command::SetAccent(a) => {
                self.spaces[self.cur_space].accent = a.map(|h| (h as f64).rem_euclid(360.0));
                self.refresh_look();
            }
            Command::SetHue(h) => {
                self.spaces[self.cur_space].hue = (*h as f64).rem_euclid(360.0);
                self.refresh_look();
            }
            Command::ThemeExport => {
                self.theme_export();
            }
            Command::ThemeImport(p) => self.theme_import(Path::new(p)),
            Command::ResetLook => {
                let sp = &mut self.spaces[self.cur_space];
                sp.mode = ModeChoice::FollowBackground;
                sp.accent = None;
                self.apply_style(Style::DEFAULT);
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_names_are_file_safe() {
        assert_eq!(file_safe("업무/개인: 1"), "업무_개인_ 1");
        assert_eq!(file_safe(" .. "), "공간");
        assert_eq!(file_safe("a\u{0}b"), "a_b");
    }

    #[test]
    fn swatches_cover_builtin_themes() {
        let s = swatches();
        assert_eq!(s.len(), eve_ui::wallpaper::BUILTIN.len());
        assert!(s.iter().all(|(_, ko, _)| !ko.is_empty()));
    }
}
