//! 화면 밖 그리기 페이지의 끌어 놓기: CEF의 `start_dragging` 뒤로 마우스 이동·떼기를 `drag_target_*`·
//! `drag_source_*`로 보낸다 (순서는 [`crate::drag::DragSession`]).
//!
//! CEF를 부를 때는 `Shared` 잠금을 풀어 둔다 (CEF가 그 안에서 `update_drag_cursor`를 부를 수 있다).

use std::sync::{Arc, Mutex};

use cef::*;

use super::client::Shared;
use super::input;
use crate::api::{InputEvent, KeyKind, MouseButton, PageEvent, PageId};
use crate::drag::{DragEnd, DragSession, DragStep};

/// 끄는 중인 것: 상태, CEF가 준 끌 거리, 허용된 작업
pub(crate) struct ActiveDrag {
    pub session: DragSession,
    pub data: DragData,
    pub ops: DragOperationsMask,
}

/// `start_dragging`: 끌기를 맡는다
pub(crate) fn start(
    shared: &Arc<Mutex<Shared>>,
    page: PageId,
    data: &DragData,
    ops: DragOperationsMask,
    at: (f32, f32),
) {
    let text = CefString::from(&data.fragment_text()).to_string();
    let link = (data.is_link() != 0).then(|| CefString::from(&data.link_url()).to_string()).filter(|l| !l.is_empty());
    let session = DragSession::new(text.clone(), link.clone(), at);
    let mut s = shared.lock().unwrap();
    s.drags.insert(page, ActiveDrag { session, data: Clone::clone(data), ops });
    s.events.push((page, PageEvent::DragStarted { text, link }));
}

/// `update_drag_cursor`: 받는 곳이 바뀌면 알린다
pub(crate) fn cursor(shared: &Arc<Mutex<Shared>>, page: PageId, op: DragOperationsMask) {
    let mut s = shared.lock().unwrap();
    let Some(d) = s.drags.get_mut(&page) else { return };
    let op: cef::sys::cef_drag_operations_mask_t = op.into();
    #[allow(clippy::unnecessary_cast)] // Windows는 i32, 그 밖은 u32
    if d.session.set_op(op.0 as u32) {
        let accepts = d.session.accepts();
        s.events.push((page, PageEvent::DragAccept(accepts)));
    }
}

/// 끄는 중이면 입력을 끌기로 쓴다. 끌기가 아니면 입력을 그대로 돌려준다
pub(crate) fn input(
    shared: &Arc<Mutex<Shared>>,
    page: PageId,
    h: &BrowserHost,
    ev: InputEvent,
    held: u32,
) -> Option<InputEvent> {
    if !shared.lock().unwrap().drags.contains_key(&page) {
        return Some(ev);
    }
    match ev {
        InputEvent::MouseMove { x, y, mods } => {
            let (step, mut data, ops) = {
                let mut s = shared.lock().unwrap();
                let d = s.drags.get_mut(&page)?;
                (d.session.on_move(x, y), Clone::clone(&d.data), d.ops)
            };
            let e = input::mouse(x, y, mods, held);
            match step {
                DragStep::Enter => h.drag_target_drag_enter(Some(&mut data), Some(&e), ops),
                DragStep::Over => h.drag_target_drag_over(Some(&e), ops),
            }
            None
        }
        InputEvent::MouseButton { x, y, button: MouseButton::Left, down: false, mods, .. } => {
            let mut d = shared.lock().unwrap().drags.remove(&page)?;
            let end = d.session.on_up(x, y);
            if end.drop {
                h.drag_target_drop(Some(&input::mouse(x, y, mods, held)));
            } else if d.session.entered() {
                h.drag_target_drag_leave();
            }
            finish(shared, page, h, d, end, (x, y));
            None
        }
        InputEvent::Key { kind: KeyKind::Down, windows_key_code: 27, .. } => {
            cancel(shared, page, h);
            None
        }
        // 끄는 동안 다른 단추·바퀴는 버린다. 글쇠는 페이지로 (Shift·Ctrl로 작업을 바꾸는 사이트가 있다)
        InputEvent::MouseButton { .. } | InputEvent::Wheel { .. } => None,
        ev => Some(ev),
    }
}

/// 아무 데도 놓지 않고 끝낸다
pub(crate) fn cancel(shared: &Arc<Mutex<Shared>>, page: PageId, h: &BrowserHost) {
    let Some(mut d) = shared.lock().unwrap().drags.remove(&page) else { return };
    let end = d.session.cancel(0.0, 0.0);
    if d.session.entered() {
        h.drag_target_drag_leave();
    }
    finish(shared, page, h, d, end, (0.0, 0.0));
}

fn finish(shared: &Arc<Mutex<Shared>>, page: PageId, h: &BrowserHost, d: ActiveDrag, end: DragEnd, at: (f32, f32)) {
    let op = DragOperationsMask::from(cef::sys::cef_drag_operations_mask_t(end.op as _));
    h.drag_source_ended_at(at.0.round() as _, at.1.round() as _, op);
    h.drag_source_system_drag_ended();
    let ActiveDrag { session, .. } = d;
    shared.lock().unwrap().events.push((
        page,
        PageEvent::DragEnded {
            text: session.text,
            link: session.link,
            accepted: end.drop,
            moved: end.moved,
            canceled: end.canceled,
        },
    ));
}
