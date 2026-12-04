//! 옆 패널의 메모 칸 (`docs/design.md` 20.2): 위에 쓰는 칸, 아래 메모 카드 목록(새것이 위).
//! "이 페이지만"을 켜면 지금 페이지(PDF 포함)의 메모만 보인다.

use egui::{
    Align2, CornerRadius, Id, Key, Modifiers, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};

use crate::backdrop::Look;
use crate::chrome::Action;
use crate::command::Command;
use crate::tokens::radius;

/// 메모 카드 하나 (앱이 채운다)
#[derive(Clone, Debug, PartialEq)]
pub struct NoteView {
    pub id: u64,
    pub text: String,
    /// 출처 (페이지 제목, 없으면 주소). 주소가 없는 메모는 빈 글
    pub source: String,
    pub has_url: bool,
    /// "방금", "3분 전" 같은 때
    pub when: String,
}

/// 메모 칸에 그릴 것
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotesView {
    pub notes: Vec<NoteView>,
    /// "이 페이지만"이 켜져 있다
    pub only_page: bool,
    /// 지금 페이지의 메모 수 (스위치 옆에)
    pub page_count: usize,
    /// 지금 페이지가 메모를 묶을 수 있는 페이지인가 (새 탭이면 아님)
    pub page_ok: bool,
}

/// 메모 칸이 프레임 사이에 기억하는 것
#[derive(Default)]
pub struct NotesUi {
    draft: String,
    /// 고치는 중인 메모 (번호, 글)
    editing: Option<(u64, String)>,
    focus: bool,
}

impl NotesUi {
    /// 다음 장에 쓰는 칸에 커서를 둔다
    pub fn focus(&mut self) {
        self.focus = true;
    }
}

const PAD: f32 = 14.0;
const INPUT_H: f32 = 84.0;

/// 메모 칸을 `body`에 그린다
pub(crate) fn body(ui: &mut Ui, lk: &Look, st: &mut NotesUi, v: &NotesView, body: Rect, out: &mut Vec<Action>) {
    let p = ui.painter().clone();
    // 쓰는 칸
    let input = Rect::from_min_size(body.min + vec2(PAD, 10.0), vec2(body.width() - 2.0 * PAD, INPUT_H));
    p.rect_filled(input, CornerRadius::same(12), lk.hover);
    p.rect_stroke(input, CornerRadius::same(12), Stroke::new(1.0_f32, lk.edge), StrokeKind::Inside);
    let add_r = Rect::from_min_size(pos2(input.max.x - 8.0 - 64.0, input.max.y - 8.0 - 26.0), vec2(64.0, 26.0));
    let edit_r = Rect::from_min_max(input.min + vec2(12.0, 10.0), pos2(input.max.x - 12.0, add_r.min.y - 2.0));
    let id = Id::unique("eve-notes-input");
    let has_focus = ui.memory(|m| m.has_focus(id));
    let send = has_focus && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
    let mut child = ui.new_child(UiBuilder::new().max_rect(edit_r));
    let resp = child.add_sized(
        edit_r.size(),
        egui::TextEdit::multiline(&mut st.draft)
            .id(id)
            .frame(egui::Frame::NONE)
            .desired_rows(2)
            .font(crate::tokens::font(13.5))
            .text_color(lk.text)
            .hint_text("메모 쓰기 · Ctrl+Enter로 더하기"),
    );
    if st.focus {
        resp.request_focus();
        st.focus = false;
    }
    let can_add = !st.draft.trim().is_empty();
    let aresp = ui.interact(add_r, Id::unique("eve-notes-add"), Sense::click());
    let fill = if !can_add {
        lk.selected
    } else if aresp.hovered() {
        lk.accent.gamma_multiply(0.88)
    } else {
        lk.accent
    };
    p.rect_filled(add_r, 13.0_f32, fill);
    p.text(
        add_r.center(),
        Align2::CENTER_CENTER,
        "더하기",
        crate::tokens::font(12.5),
        if can_add { lk.on_accent } else { lk.text_faint },
    );
    if can_add && (aresp.on_hover_text("더하기 (Ctrl+Enter)").clicked() || send) {
        out.push(Action::Command(Command::AddNote(st.draft.trim().to_string())));
        st.draft.clear();
        st.focus = true;
    }

    // "이 페이지만" 줄
    let row = Rect::from_min_size(pos2(input.min.x, input.max.y + 10.0), vec2(input.width(), 28.0));
    if v.page_ok {
        let sw = Rect::from_min_size(pos2(row.min.x, row.center().y - 10.0), vec2(36.0, 20.0));
        let label_r = Rect::from_min_max(pos2(sw.max.x + 8.0, row.min.y), pos2(row.center().x + 60.0, row.max.y));
        let sid = Id::unique("eve-notes-only");
        let row_hit = ui.interact(sw.union(label_r), sid.with("row"), Sense::click());
        if crate::site::switch(ui, lk, sw, v.only_page, sid) || row_hit.clicked() {
            out.push(Action::Command(Command::NotesOnlyPage(!v.only_page)));
        }
        p.text(
            pos2(label_r.min.x, row.center().y),
            Align2::LEFT_CENTER,
            format!("이 페이지만 ({})", v.page_count),
            crate::tokens::font(12.5),
            lk.text,
        );
    }
    p.text(
        pos2(row.max.x, row.center().y),
        Align2::RIGHT_CENTER,
        format!("메모 {}개", v.notes.len()),
        crate::tokens::font(11.5),
        lk.text_faint,
    );

    // 카드 목록
    let list = Rect::from_min_max(pos2(body.min.x, row.max.y + 8.0), body.max - vec2(0.0, 8.0));
    if v.notes.is_empty() {
        let msg = if v.only_page {
            "이 페이지에 남긴 메모가 없습니다"
        } else {
            "아직 메모가 없습니다"
        };
        p.text(
            pos2(list.center().x, list.min.y + 48.0),
            Align2::CENTER_CENTER,
            msg,
            crate::tokens::font(12.5),
            lk.text_faint,
        );
        return;
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(list));
    egui::ScrollArea::vertical().id_salt("eve-notes-list").auto_shrink([false, false]).show(&mut child, |ui| {
        let w = list.width() - 2.0 * PAD;
        for n in &v.notes {
            ui.horizontal(|ui| {
                ui.add_space(PAD);
                ui.vertical(|ui| {
                    ui.set_width(w);
                    card(ui, lk, st, n, w, out);
                });
            });
            ui.add_space(8.0);
        }
    });
}

fn card(ui: &mut Ui, lk: &Look, st: &mut NotesUi, n: &NoteView, w: f32, out: &mut Vec<Action>) {
    egui::Frame::new().fill(lk.hover).corner_radius(radius::control()).inner_margin(10.0).show(ui, |ui| {
        ui.set_width(w - 20.0);
        let editing = st.editing.as_ref().is_some_and(|(id, _)| *id == n.id);
        if editing {
            let (_, text) = st.editing.as_mut().unwrap();
            ui.add(
                egui::TextEdit::multiline(text)
                    .id(Id::unique(("eve-note-edit", n.id)))
                    .desired_rows(3)
                    .desired_width(w - 20.0)
                    .font(crate::tokens::font(13.0)),
            );
            ui.horizontal(|ui| {
                if link(ui, lk, "저장", true) {
                    let (id, text) = st.editing.take().unwrap();
                    out.push(Action::Command(Command::EditNote(id, text)));
                }
                if link(ui, lk, "취소", false) {
                    st.editing = None;
                }
            });
            return;
        }
        ui.add(egui::Label::new(RichText::new(&n.text).size(13.0).color(lk.text)).wrap());
        ui.add_space(4.0);
        let meta = if n.source.is_empty() { n.when.clone() } else { format!("{} · {}", n.source, n.when) };
        ui.add(egui::Label::new(RichText::new(meta).size(11.0).color(lk.text_faint)).truncate());
        ui.horizontal(|ui| {
            if n.has_url && link(ui, lk, "열기", false) {
                out.push(Action::Command(Command::OpenNoteSource(n.id)));
            }
            if link(ui, lk, "복사", false) {
                ui.ctx().copy_text(n.text.clone());
            }
            if link(ui, lk, "고치기", false) {
                st.editing = Some((n.id, n.text.clone()));
            }
            if link(ui, lk, "지우기", false) {
                out.push(Action::Command(Command::DeleteNote(n.id)));
            }
        });
    });
}

/// 작은 글자 단추. 누르면 true
fn link(ui: &mut Ui, lk: &Look, label: &str, strong: bool) -> bool {
    let color = if strong { lk.accent } else { lk.text_dim };
    let r = ui.add(egui::Label::new(RichText::new(label).size(11.5).color(color)).sense(Sense::click()));
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if r.hovered() {
        ui.painter().line_segment(
            [pos2(r.rect.min.x, r.rect.max.y), r.rect.max],
            Stroke::new(1.0_f32, color.gamma_multiply(0.6)),
        );
    }
    r.clicked()
}
