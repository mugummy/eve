//! [`InputEvent`]를 CEF 마우스·키보드·IME 이벤트로 보낸다.

use cef::*;

use crate::api::{InputEvent, KeyKind, Mods, MouseButton};

const SHIFT: u32 = 1 << 1;
const CONTROL: u32 = 1 << 2;
const ALT: u32 = 1 << 3;
const COMMAND: u32 = 1 << 7;

/// CEF의 `cef_event_flags_t` 값
pub(crate) fn flags(m: Mods) -> u32 {
    (if m.shift { SHIFT } else { 0 })
        | (if m.ctrl { CONTROL } else { 0 })
        | (if m.alt { ALT } else { 0 })
        | (if m.meta { COMMAND } else { 0 })
}

pub(crate) fn mouse(x: f32, y: f32, mods: Mods) -> MouseEvent {
    MouseEvent { x: x.round() as _, y: y.round() as _, modifiers: flags(mods) }
}

pub(crate) fn send(h: &BrowserHost, ev: InputEvent) {
    match ev {
        InputEvent::MouseMove { x, y, mods } => h.send_mouse_move_event(Some(&mouse(x, y, mods)), 0),
        InputEvent::MouseLeave => h.send_mouse_move_event(Some(&mouse(0.0, 0.0, Mods::default())), 1),
        InputEvent::MouseButton { x, y, button, down, clicks, mods } => {
            let b = match button {
                MouseButton::Left => MouseButtonType::LEFT,
                MouseButton::Middle => MouseButtonType::MIDDLE,
                MouseButton::Right => MouseButtonType::RIGHT,
            };
            h.send_mouse_click_event(Some(&mouse(x, y, mods)), b, (!down) as _, clicks.max(1) as _);
        }
        InputEvent::Wheel { x, y, dx, dy, mods } => {
            h.send_mouse_wheel_event(Some(&mouse(x, y, mods)), dx.round() as _, dy.round() as _)
        }
        InputEvent::Key { kind, windows_key_code, native_key_code, character, mods } => {
            let ch = character.map(|c| {
                let mut buf = [0u16; 2];
                c.encode_utf16(&mut buf)[0]
            });
            let e = KeyEvent {
                size: std::mem::size_of::<KeyEvent>(),
                type_: match kind {
                    KeyKind::Down => KeyEventType::RAWKEYDOWN,
                    KeyKind::Up => KeyEventType::KEYUP,
                    KeyKind::Char => KeyEventType::CHAR,
                },
                modifiers: flags(mods),
                windows_key_code,
                native_key_code,
                character: ch.unwrap_or(0),
                unmodified_character: ch.unwrap_or(0),
                ..Default::default()
            };
            h.send_key_event(Some(&e));
        }
        InputEvent::ImeSet { text, cursor } => {
            let r = Range { from: cursor as _, to: cursor as _ };
            h.ime_set_composition(Some(&CefString::from(text.as_str())), None, None, Some(&r));
        }
        InputEvent::ImeCommit(text) => h.ime_commit_text(Some(&CefString::from(text.as_str())), None, 0),
        InputEvent::ImeCancel => h.ime_cancel_composition(),
        InputEvent::Focus(f) => h.set_focus(f as _),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_match_cef_values() {
        assert_eq!(flags(Mods { shift: true, ..Default::default() }), 2);
        assert_eq!(flags(Mods { ctrl: true, alt: true, ..Default::default() }), 4 | 8);
        assert_eq!(flags(Mods { meta: true, ..Default::default() }), 128);
    }
}
