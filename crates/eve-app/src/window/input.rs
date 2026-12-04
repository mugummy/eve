//! winit 입력 → 엔진 입력 (`eve_engine::InputEvent`).
//!
//! - 좌표: 창의 물리 픽셀 → 페이지의 CSS 픽셀 (화면 배율과 콘텐츠 영역 위치를 뺀다)
//! - 키: 크롬은 Windows 가상 키 코드(VK)로 키를 안다. 누름(Down) + 글자(Char) + 뗌(Up)
//! - 한글 입력(IME): 조합 중 글자·확정·취소
//! - 휠: 한 칸에 크롬과 같은 거리 (OS마다 다르다)

use eve_engine::{InputEvent, KeyKind, Mods};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, Ime, MouseScrollDelta};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};

/// 휠 한 칸에 크롬이 움직이는 거리 (CSS 픽셀). winit은 한 칸을 1.0줄로 준다
#[cfg(windows)]
pub const NOTCH_PX: f32 = 100.0; // 3줄 × 33.3px (Windows 기본 설정)
#[cfg(target_os = "macos")]
pub const NOTCH_PX: f32 = 40.0;
#[cfg(not(any(windows, target_os = "macos")))]
pub const NOTCH_PX: f32 = 53.0; // 크로미움 Linux 기본값

pub fn mods_of(m: ModifiersState) -> Mods {
    Mods { shift: m.shift_key(), ctrl: m.control_key(), alt: m.alt_key(), meta: m.super_key() }
}

/// 창의 물리 픽셀 → 페이지의 CSS 픽셀. `rect`는 egui 논리 좌표의 콘텐츠 영역
pub fn to_css(p: PhysicalPosition<f64>, rect: egui::Rect, scale: f32) -> (f32, f32) {
    (p.x as f32 / scale - rect.min.x, p.y as f32 / scale - rect.min.y)
}

pub fn wheel(delta: MouseScrollDelta, scale: f32) -> (f32, f32) {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => (x * NOTCH_PX, y * NOTCH_PX),
        MouseScrollDelta::PixelDelta(p) => (p.x as f32 / scale, p.y as f32 / scale),
    }
}

/// winit 키 이벤트 → 엔진 키 이벤트
pub fn key_events_of(e: &winit::event::KeyEvent, mods: Mods) -> Vec<InputEvent> {
    let PhysicalKey::Code(code) = e.physical_key else { return vec![] };
    key_events(code, e.state == ElementState::Pressed, e.text.as_deref(), mods, native_code(e.physical_key))
}

/// 누름: `Down` (+ 글자가 있으면 `Char`), 뗌: `Up`.
/// Ctrl·Cmd 단축키는 글자를 보내지 않는다 (AltGr = Ctrl+Alt로 치는 글자는 보낸다)
pub fn key_events(code: KeyCode, pressed: bool, text: Option<&str>, mods: Mods, native: i32) -> Vec<InputEvent> {
    let vk = vk_code(code);
    let key =
        |kind, character| InputEvent::Key { kind, windows_key_code: vk, native_key_code: native, character, mods };
    if !pressed {
        return vec![key(KeyKind::Up, None)];
    }
    let mut out = vec![key(KeyKind::Down, None)];
    let shortcut = (mods.ctrl && !mods.alt) || mods.meta;
    if !shortcut {
        for c in text.unwrap_or("").chars().filter(|c| *c == '\r' || !c.is_control()) {
            out.push(key(KeyKind::Char, Some(c)));
        }
    }
    out
}

/// OS의 키 스캔 코드 (Linux는 X 키 코드 = evdev + 8)
fn native_code(k: PhysicalKey) -> i32 {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        use winit::platform::scancode::PhysicalKeyExtScancode;
        let sc = k.to_scancode().unwrap_or(0) as i32;
        if cfg!(target_os = "linux") && sc != 0 { sc + 8 } else { sc }
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = k;
        0
    }
}

/// 크롬이 쓰는 Windows 가상 키 코드 (VK_*)
pub fn vk_code(k: KeyCode) -> i32 {
    use KeyCode as K;
    let letters = [
        K::KeyA,
        K::KeyB,
        K::KeyC,
        K::KeyD,
        K::KeyE,
        K::KeyF,
        K::KeyG,
        K::KeyH,
        K::KeyI,
        K::KeyJ,
        K::KeyK,
        K::KeyL,
        K::KeyM,
        K::KeyN,
        K::KeyO,
        K::KeyP,
        K::KeyQ,
        K::KeyR,
        K::KeyS,
        K::KeyT,
        K::KeyU,
        K::KeyV,
        K::KeyW,
        K::KeyX,
        K::KeyY,
        K::KeyZ,
    ];
    if let Some(i) = letters.iter().position(|x| *x == k) {
        return 0x41 + i as i32;
    }
    let digits =
        [K::Digit0, K::Digit1, K::Digit2, K::Digit3, K::Digit4, K::Digit5, K::Digit6, K::Digit7, K::Digit8, K::Digit9];
    if let Some(i) = digits.iter().position(|x| *x == k) {
        return 0x30 + i as i32;
    }
    let numpad = [
        K::Numpad0,
        K::Numpad1,
        K::Numpad2,
        K::Numpad3,
        K::Numpad4,
        K::Numpad5,
        K::Numpad6,
        K::Numpad7,
        K::Numpad8,
        K::Numpad9,
    ];
    if let Some(i) = numpad.iter().position(|x| *x == k) {
        return 0x60 + i as i32;
    }
    let fkeys = [
        K::F1,
        K::F2,
        K::F3,
        K::F4,
        K::F5,
        K::F6,
        K::F7,
        K::F8,
        K::F9,
        K::F10,
        K::F11,
        K::F12,
        K::F13,
        K::F14,
        K::F15,
        K::F16,
        K::F17,
        K::F18,
        K::F19,
        K::F20,
        K::F21,
        K::F22,
        K::F23,
        K::F24,
    ];
    if let Some(i) = fkeys.iter().position(|x| *x == k) {
        return 0x70 + i as i32;
    }
    match k {
        K::Backspace => 0x08,
        K::Tab => 0x09,
        K::Enter | K::NumpadEnter => 0x0D,
        K::ShiftLeft | K::ShiftRight => 0x10,
        K::ControlLeft | K::ControlRight => 0x11,
        K::AltLeft | K::AltRight => 0x12,
        K::Pause => 0x13,
        K::CapsLock => 0x14,
        K::Lang1 => 0x15, // 한/영
        K::Lang2 => 0x19, // 한자
        K::Escape => 0x1B,
        K::Convert => 0x1C,
        K::NonConvert => 0x1D,
        K::Space => 0x20,
        K::PageUp => 0x21,
        K::PageDown => 0x22,
        K::End => 0x23,
        K::Home => 0x24,
        K::ArrowLeft => 0x25,
        K::ArrowUp => 0x26,
        K::ArrowRight => 0x27,
        K::ArrowDown => 0x28,
        K::PrintScreen => 0x2C,
        K::Insert => 0x2D,
        K::Delete => 0x2E,
        K::SuperLeft => 0x5B,
        K::SuperRight => 0x5C,
        K::ContextMenu => 0x5D,
        K::NumpadMultiply => 0x6A,
        K::NumpadAdd => 0x6B,
        K::NumpadSubtract => 0x6D,
        K::NumpadDecimal => 0x6E,
        K::NumpadDivide => 0x6F,
        K::NumLock => 0x90,
        K::ScrollLock => 0x91,
        K::BrowserBack => 0xA6,
        K::BrowserForward => 0xA7,
        K::BrowserRefresh => 0xA8,
        K::BrowserStop => 0xA9,
        K::BrowserSearch => 0xAA,
        K::BrowserFavorites => 0xAB,
        K::BrowserHome => 0xAC,
        K::AudioVolumeMute => 0xAD,
        K::AudioVolumeDown => 0xAE,
        K::AudioVolumeUp => 0xAF,
        K::MediaTrackNext => 0xB0,
        K::MediaTrackPrevious => 0xB1,
        K::MediaStop => 0xB2,
        K::MediaPlayPause => 0xB3,
        K::Semicolon => 0xBA,
        K::Equal => 0xBB,
        K::Comma => 0xBC,
        K::Minus => 0xBD,
        K::Period => 0xBE,
        K::Slash => 0xBF,
        K::Backquote => 0xC0,
        K::BracketLeft => 0xDB,
        K::Backslash => 0xDC,
        K::BracketRight => 0xDD,
        K::Quote => 0xDE,
        K::IntlBackslash => 0xE2,
        _ => 0,
    }
}

/// 한글 입력. 조합 커서는 UTF-16 단위 (크롬이 쓰는 단위)
pub fn ime(e: &Ime) -> Option<InputEvent> {
    match e {
        Ime::Preedit(t, _) if t.is_empty() => Some(InputEvent::ImeCancel),
        Ime::Preedit(t, cursor) => {
            let end = cursor.map_or(t.len(), |(_, end)| end.min(t.len()));
            let end = if t.is_char_boundary(end) { end } else { t.len() };
            Some(InputEvent::ImeSet { text: t.clone(), cursor: t[..end].encode_utf16().count() as u32 })
        }
        Ime::Commit(t) => Some(InputEvent::ImeCommit(t.clone())),
        Ime::Enabled | Ime::Disabled => None,
    }
}

/// 다운로드 패널: Ctrl+Shift+J (macOS ⌘⇧J). Ctrl+J는 AI 도우미가 쓴다
pub fn downloads_key(code: KeyCode, cmd: bool, shift: bool) -> bool {
    code == KeyCode::KeyJ && cmd && shift
}

/// 옆 패널 메모: Ctrl+Shift+M (macOS ⌘⇧M)
pub fn notes_key(code: KeyCode, cmd: bool, shift: bool) -> bool {
    code == KeyCode::KeyM && cmd && shift
}

/// 설정 창: Ctrl+, (macOS ⌘,)
pub fn settings_key(code: KeyCode, cmd: bool, shift: bool) -> bool {
    code == KeyCode::Comma && cmd && !shift
}

/// 창에 끌어다 놓은 파일의 쓰임
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// `.evetheme` → 지금 공간의 테마로
    Theme,
    /// 그림 → 지금 공간의 배경으로
    Wallpaper,
}

pub fn dropped_file_kind(path: &std::path::Path) -> Option<Dropped> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "evetheme" => Some(Dropped::Theme),
        "png" | "jpg" | "jpeg" | "webp" | "gif" => Some(Dropped::Wallpaper),
        _ => None,
    }
}

/// 영상 단축키: Ctrl(macOS는 Cmd)+Alt와 함께 Space 재생·멈춤, ←/→ 10초, `,`/`.` 속도 0.25배, ↑/↓ 음량 10%,
/// P 화면 속 화면. 두 수식키가 다 있어야 해서 페이지의 글 쓰기·단축키와 겹치지 않는다
pub fn media_key(code: KeyCode, cmd: bool, alt: bool, _shift: bool) -> Option<crate::media::MediaCommand> {
    use crate::media::MediaCommand as M;
    if !(cmd && alt) {
        return None;
    }
    Some(match code {
        KeyCode::Space => M::TogglePlay,
        KeyCode::ArrowRight => M::Seek(10.0),
        KeyCode::ArrowLeft => M::Seek(-10.0),
        KeyCode::Period => M::RateStep(0.25),
        KeyCode::Comma => M::RateStep(-0.25),
        KeyCode::ArrowUp => M::VolumeStep(0.1),
        KeyCode::ArrowDown => M::VolumeStep(-0.1),
        KeyCode::KeyP => M::TogglePip,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::MediaCommand;

    #[test]
    fn settings_key_is_cmd_comma() {
        assert!(settings_key(KeyCode::Comma, true, false));
        assert!(!settings_key(KeyCode::Comma, false, false));
        assert!(!settings_key(KeyCode::Comma, true, true));
        assert!(!settings_key(KeyCode::Period, true, false));
    }

    #[test]
    fn dropped_file_kind_by_extension() {
        use std::path::Path;
        assert_eq!(dropped_file_kind(Path::new("/x/a.EVETHEME")), Some(Dropped::Theme));
        assert_eq!(dropped_file_kind(Path::new("C:/사진/b.JPG")), Some(Dropped::Wallpaper));
        for p in ["b.png", "b.jpeg", "b.webp", "b.gif"] {
            assert_eq!(dropped_file_kind(Path::new(p)), Some(Dropped::Wallpaper), "{p}");
        }
        assert_eq!(dropped_file_kind(Path::new("c.txt")), None);
        assert_eq!(dropped_file_kind(Path::new("evetheme")), None);
    }

    #[test]
    fn notes_key_is_cmd_shift_m() {
        assert!(notes_key(KeyCode::KeyM, true, true));
        assert!(!notes_key(KeyCode::KeyM, true, false));
        assert!(!notes_key(KeyCode::KeyN, true, true));
    }

    #[test]
    fn downloads_key_is_cmd_shift_j() {
        assert!(downloads_key(KeyCode::KeyJ, true, true));
        // Ctrl+J는 AI 도우미
        assert!(!downloads_key(KeyCode::KeyJ, true, false));
        assert!(!downloads_key(KeyCode::KeyJ, false, true));
        assert!(!downloads_key(KeyCode::KeyK, true, true));
    }

    #[test]
    fn media_keys_need_cmd_and_alt() {
        assert!(matches!(media_key(KeyCode::Space, true, true, false), Some(MediaCommand::TogglePlay)));
        assert!(matches!(media_key(KeyCode::ArrowRight, true, true, false), Some(MediaCommand::Seek(s)) if s == 10.0));
        assert!(matches!(media_key(KeyCode::ArrowLeft, true, true, false), Some(MediaCommand::Seek(s)) if s == -10.0));
        assert!(matches!(media_key(KeyCode::Period, true, true, false), Some(MediaCommand::RateStep(s)) if s == 0.25));
        assert!(matches!(media_key(KeyCode::Comma, true, true, false), Some(MediaCommand::RateStep(s)) if s == -0.25));
        assert!(
            matches!(media_key(KeyCode::ArrowUp, true, true, false), Some(MediaCommand::VolumeStep(s)) if s == 0.1)
        );
        assert!(
            matches!(media_key(KeyCode::ArrowDown, true, true, false), Some(MediaCommand::VolumeStep(s)) if s == -0.1)
        );
        assert!(matches!(media_key(KeyCode::KeyP, true, true, false), Some(MediaCommand::TogglePip)));
        // 수식키가 모자라면 페이지로 (글 쓰기를 막지 않는다)
        assert!(media_key(KeyCode::Space, false, false, false).is_none());
        assert!(media_key(KeyCode::Space, true, false, false).is_none());
        assert!(media_key(KeyCode::Space, false, true, false).is_none());
        assert!(media_key(KeyCode::KeyA, true, true, false).is_none());
    }

    #[test]
    fn mouse_position_is_css_pixels() {
        // 배율 2, 콘텐츠 영역은 논리 좌표 (0, 80)부터
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 80.0), egui::vec2(640.0, 400.0));
        assert_eq!(to_css(PhysicalPosition::new(200.0, 360.0), rect, 2.0), (100.0, 100.0));
        assert_eq!(to_css(PhysicalPosition::new(200.0, 360.0), rect, 1.0), (200.0, 280.0));
    }

    #[test]
    fn mods_follow_winit() {
        let m = mods_of(ModifiersState::SHIFT | ModifiersState::CONTROL);
        assert!(m.shift && m.ctrl && !m.alt && !m.meta);
        assert!(mods_of(ModifiersState::SUPER).meta);
    }

    #[test]
    fn letter_key_makes_down_and_char() {
        let ev = press(KeyCode::KeyA, Some("a"), Mods::default());
        assert_eq!(ev.len(), 2);
        assert!(matches!(ev[0], InputEvent::Key { kind: KeyKind::Down, windows_key_code: 0x41, character: None, .. }));
        assert!(matches!(
            ev[1],
            InputEvent::Key { kind: KeyKind::Char, windows_key_code: 0x41, character: Some('a'), .. }
        ));
        let up = key_events(KeyCode::KeyA, false, None, Mods::default(), 0);
        assert!(matches!(up[..], [InputEvent::Key { kind: KeyKind::Up, windows_key_code: 0x41, .. }]));
    }

    #[test]
    fn enter_backspace_arrows_have_vk_codes() {
        for (k, vk) in [
            (KeyCode::Enter, 0x0D),
            (KeyCode::Backspace, 0x08),
            (KeyCode::ArrowLeft, 0x25),
            (KeyCode::ArrowUp, 0x26),
            (KeyCode::ArrowRight, 0x27),
            (KeyCode::ArrowDown, 0x28),
            (KeyCode::Tab, 0x09),
            (KeyCode::Escape, 0x1B),
            (KeyCode::Delete, 0x2E),
            (KeyCode::F5, 0x74),
            (KeyCode::Digit7, 0x37),
            (KeyCode::Lang1, 0x15),
            (KeyCode::Slash, 0xBF),
        ] {
            assert_eq!(vk_code(k), vk, "{k:?}");
        }
        // Enter는 글자 '\r'도 보낸다 (폼 제출), Backspace는 누름만
        assert_eq!(press(KeyCode::Enter, Some("\r"), Mods::default()).len(), 2);
        assert_eq!(press(KeyCode::Backspace, Some("\u{8}"), Mods::default()).len(), 1);
    }

    #[test]
    fn ctrl_c_has_no_char_event() {
        let ctrl = Mods { ctrl: true, ..Default::default() };
        assert_eq!(press(KeyCode::KeyC, Some("c"), ctrl).len(), 1);
        let meta = Mods { meta: true, ..Default::default() };
        assert_eq!(press(KeyCode::KeyC, Some("c"), meta).len(), 1);
        // AltGr(=Ctrl+Alt)로 치는 글자는 보낸다 (유럽 자판의 @, € 등)
        let altgr = Mods { ctrl: true, alt: true, ..Default::default() };
        assert_eq!(press(KeyCode::KeyE, Some("€"), altgr).len(), 2);
    }

    #[test]
    fn ime_preedit_commit_and_cancel() {
        let set = |t: &str| ime(&Ime::Preedit(t.into(), Some((t.len(), t.len()))));
        assert_eq!(set("ㅎ"), Some(InputEvent::ImeSet { text: "ㅎ".into(), cursor: 1 }));
        assert_eq!(set("하"), Some(InputEvent::ImeSet { text: "하".into(), cursor: 1 }));
        assert_eq!(set("한"), Some(InputEvent::ImeSet { text: "한".into(), cursor: 1 }));
        assert_eq!(set("한ㄱ"), Some(InputEvent::ImeSet { text: "한ㄱ".into(), cursor: 2 }));
        assert_eq!(ime(&Ime::Commit("한".into())), Some(InputEvent::ImeCommit("한".into())));
        assert_eq!(ime(&Ime::Preedit(String::new(), None)), Some(InputEvent::ImeCancel));
        assert_eq!(ime(&Ime::Enabled), None);
        assert_eq!(ime(&Ime::Disabled), None);
    }

    #[test]
    fn wheel_notch_matches_chrome() {
        let (_, y) = wheel(MouseScrollDelta::LineDelta(0.0, -1.0), 1.0);
        assert_eq!(y, -NOTCH_PX);
        let expected = if cfg!(windows) {
            100.0
        } else if cfg!(target_os = "macos") {
            40.0
        } else {
            53.0
        };
        assert_eq!(NOTCH_PX, expected);
        // 터치패드(픽셀 단위)는 배율만 뺀다
        assert_eq!(wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(10.0, 30.0)), 2.0), (5.0, 15.0));
    }

    fn press(k: KeyCode, text: Option<&str>, m: Mods) -> Vec<InputEvent> {
        key_events(k, true, text, m, 0)
    }
}
