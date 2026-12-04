//! 화면 밖 그리기(OSR) 페이지 안의 끌어 놓기 상태.
//!
//! CEF는 끌기가 시작되면 `start_dragging`을 부르고, 끄는 동안의 이동·놓기는 우리가 `drag_target_*`·
//! `drag_source_*`로 알려 줘야 한다. 이 모듈은 그 순서를 엔진 없이 시험할 수 있게 상태로만 둔다.

/// 이동을 페이지에 알리는 방법
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragStep {
    /// 처음 들어옴 (`drag_target_drag_enter`)
    Enter,
    /// 계속 움직임 (`drag_target_drag_over`)
    Over,
}

/// 끌기가 끝난 모양
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragEnd {
    /// 받는 곳에 놓았다 (`drag_target_drop`). 아니면 `drag_target_drag_leave`
    pub drop: bool,
    /// 시작점에서 놓은 곳까지 거리 (CSS 픽셀)
    pub moved: f32,
    /// `drag_source_ended_at`에 줄 작업 (놓지 않았으면 0)
    pub op: u32,
    /// Esc·페이지 밖에서 놓기로 취소했다
    pub canceled: bool,
}

/// 끄는 중인 것 하나
#[derive(Clone, Debug, PartialEq)]
pub struct DragSession {
    pub text: String,
    pub link: Option<String>,
    start: (f32, f32),
    entered: bool,
    op: u32,
}

impl DragSession {
    pub fn new(text: String, link: Option<String>, start: (f32, f32)) -> DragSession {
        DragSession { text, link, start, entered: false, op: 0 }
    }

    /// 페이지에 들어간 적이 있는가 (끝낼 때 leave·drop을 보내야 하는가)
    pub fn entered(&self) -> bool {
        self.entered
    }

    /// 지금 받는 곳이 있는가
    pub fn accepts(&self) -> bool {
        self.op != 0
    }

    pub fn on_move(&mut self, _x: f32, _y: f32) -> DragStep {
        if std::mem::replace(&mut self.entered, true) { DragStep::Over } else { DragStep::Enter }
    }

    /// 페이지가 알려 준 작업 (`update_drag_cursor`). 받는 곳 여부가 바뀌었으면 true
    pub fn set_op(&mut self, op: u32) -> bool {
        let was = self.accepts();
        self.op = op;
        was != self.accepts()
    }

    fn moved(&self, x: f32, y: f32) -> f32 {
        ((x - self.start.0).powi(2) + (y - self.start.1).powi(2)).sqrt()
    }

    pub fn on_up(&mut self, x: f32, y: f32) -> DragEnd {
        let drop = self.entered && self.accepts();
        DragEnd { drop, moved: self.moved(x, y), op: if drop { self.op } else { 0 }, canceled: false }
    }

    pub fn cancel(&mut self, x: f32, y: f32) -> DragEnd {
        DragEnd { drop: false, moved: self.moved(x, y), op: 0, canceled: true }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_move_enters_then_moves_go_over() {
        let mut s = DragSession::new("글".into(), None, (10.0, 10.0));
        assert_eq!(s.on_move(12.0, 10.0), DragStep::Enter);
        assert_eq!(s.on_move(20.0, 10.0), DragStep::Over);
        assert_eq!(s.on_move(30.0, 10.0), DragStep::Over);
    }

    #[test]
    fn drop_only_where_a_target_accepts() {
        let mut s = DragSession::new("글".into(), None, (0.0, 0.0));
        s.on_move(3.0, 4.0);
        assert!(s.set_op(1), "받는 곳이 생기면 바뀜");
        assert!(!s.set_op(1), "같은 값이면 바뀌지 않음");
        let end = s.on_up(3.0, 4.0);
        assert_eq!(end, DragEnd { drop: true, moved: 5.0, op: 1, canceled: false });

        let mut s = DragSession::new("글".into(), Some("https://a.test/".into()), (0.0, 0.0));
        s.on_move(0.0, 50.0);
        let end = s.on_up(0.0, 50.0);
        assert!(!end.drop, "받는 곳이 없으면 놓지 않는다");
        assert_eq!(end.moved, 50.0);
    }

    #[test]
    fn up_without_move_does_not_drop() {
        let mut s = DragSession::new("글".into(), None, (0.0, 0.0));
        s.set_op(1);
        assert!(!s.on_up(0.0, 0.0).drop, "들어가지 않은 끌기는 놓을 곳이 없다");
    }

    #[test]
    fn cancel_never_drops() {
        let mut s = DragSession::new("글".into(), None, (0.0, 0.0));
        s.on_move(0.0, 80.0);
        s.set_op(1);
        let end = s.cancel(0.0, 80.0);
        assert!(end.canceled && !end.drop && end.op == 0);
        assert!(s.entered(), "취소해도 들어갔던 것은 안다 (leave를 보내야 함)");
    }
}
