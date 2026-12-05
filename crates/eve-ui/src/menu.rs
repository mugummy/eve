//! 메뉴 (`docs/design.md` 24): 페이지 오른쪽 클릭 메뉴와 "더 보기" 단추의 메뉴.
//! 단축키로만 하던 일을 마우스로도 할 수 있게, 줄마다 단축키를 오른쪽에 흐리게 보인다.
//! 마우스: 누르면 실행, 바깥을 누르면 닫힘. 키보드: ↑↓로 고르고 Enter, Esc로 닫는다.

use egui::{Align2, Id, Key, Modifiers, Pos2, Rect, Sense, Ui, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::chrome::Action;
use crate::command::{Command, key};
use crate::tokens::{font, radius};

pub(crate) const W: f32 = 248.0;
const ROW: f32 = 30.0;
const SEP: f32 = 9.0;
const PAD: f32 = 6.0;

/// 메뉴 줄
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Item {
        label: String,
        /// 단축키 (없으면 빈 글)
        hint: String,
        act: Action,
        /// 지금 할 수 없으면 흐리게, 누를 수 없다
        on: bool,
    },
    Sep,
}

fn item(label: impl Into<String>, hint: &str, act: Action) -> Row {
    Row::Item { label: label.into(), hint: key(hint), act, on: true }
}

fn item_if(label: impl Into<String>, hint: &str, act: Action, on: bool) -> Row {
    Row::Item { label: label.into(), hint: key(hint), act, on }
}

fn cmd(c: Command) -> Action {
    Action::Command(c)
}

/// 메뉴 하나: 어디에 무엇을
#[derive(Clone, Debug, PartialEq)]
pub struct MenuView {
    /// 메뉴 왼쪽 위 (화면 밖으로 나가면 안으로 민다)
    pub at: Pos2,
    pub rows: Vec<Row>,
}

/// 메뉴가 앱에 시키는 일 (`Command::Menu`)
#[derive(Clone, Debug, PartialEq)]
pub enum MenuOp {
    /// 메뉴를 닫는다 (Esc·바깥 클릭)
    Close,
    Back,
    Forward,
    Reload,
    Edit(EditOp),
    /// 새 탭에서 열기 (링크·그림)
    OpenNewTab(String),
    /// 글을 클립보드로
    Copy(String),
    /// 새 탭에서 검색
    Search(String),
    /// 내려받기 (그림·영상)
    Save(String),
    Media(MediaOp),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditOp {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaOp {
    TogglePlay,
    Pip,
    Faster,
    Slower,
    Louder,
    Quieter,
}

/// 오른쪽 클릭한 곳의 미디어
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Media {
    #[default]
    None,
    Image,
    Video,
    Audio,
}

/// 오른쪽 클릭한 곳 (앱이 엔진 소식으로 채운다)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageCtx {
    pub link: Option<String>,
    pub selection: String,
    pub editable: bool,
    pub media: Media,
    pub src: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_cut: bool,
    pub can_copy: bool,
    pub can_paste: bool,
    pub can_back: bool,
    pub can_forward: bool,
    /// 지금 탭의 페이지다 (Peek·옆 패널이 아니다): 읽기 모드·번역 같은 탭 기능을 보인다
    pub tab: bool,
    /// http(s) 페이지 (읽기 모드·번역·요약을 할 수 있다)
    pub web: bool,
    pub reading: bool,
    pub translated: bool,
    pub page_url: String,
}

fn op(o: MenuOp) -> Action {
    cmd(Command::Menu(o))
}

/// 고른 글을 줄여 메뉴에 보인다
fn short(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = one.chars().take(18).collect();
    if one.chars().count() > 18 { format!("{cut}…") } else { cut }
}

/// 열어도 되는 주소 (http·https·file). 그 밖의 링크(javascript: 등)는 메뉴에 넣지 않는다
fn openable(u: &str) -> bool {
    let l = u.trim().to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://") || l.starts_with("file://")
}

/// 페이지 오른쪽 클릭 메뉴의 줄들. 누른 곳에 맞는 것을 먼저, 아무것도 없는 곳이면 페이지 메뉴
pub fn page_rows(c: &PageCtx) -> Vec<Row> {
    let mut rows = vec![];
    let sep = |rows: &mut Vec<Row>| {
        if !rows.is_empty() && rows.last() != Some(&Row::Sep) {
            rows.push(Row::Sep);
        }
    };
    if let Some(l) = c.link.as_deref().filter(|l| openable(l)) {
        rows.push(item("새 탭에서 링크 열기", "", op(MenuOp::OpenNewTab(l.into()))));
        rows.push(item("링크 미리보기 (Peek)", "Shift+클릭", cmd(Command::Peek(l.into()))));
        rows.push(item("링크 주소 복사", "", op(MenuOp::Copy(l.into()))));
    }
    if let Some(src) = c.src.as_deref().filter(|s| openable(s)) {
        sep(&mut rows);
        match c.media {
            Media::Image => {
                rows.push(item("새 탭에서 그림 열기", "", op(MenuOp::OpenNewTab(src.into()))));
                rows.push(item("그림 저장", "", op(MenuOp::Save(src.into()))));
                rows.push(item("그림 주소 복사", "", op(MenuOp::Copy(src.into()))));
            }
            Media::Video | Media::Audio => {}
            Media::None => {}
        }
    }
    if matches!(c.media, Media::Video | Media::Audio) {
        sep(&mut rows);
        rows.push(item("재생 / 일시정지", "Ctrl+Alt+Space", op(MenuOp::Media(MediaOp::TogglePlay))));
        if c.media == Media::Video {
            rows.push(item("화면 속 화면", "Ctrl+Alt+P", op(MenuOp::Media(MediaOp::Pip))));
        }
        rows.push(item("빠르게 (+0.25배)", "Ctrl+Alt+.", op(MenuOp::Media(MediaOp::Faster))));
        rows.push(item("느리게 (−0.25배)", "Ctrl+Alt+,", op(MenuOp::Media(MediaOp::Slower))));
        rows.push(item("소리 키우기", "Ctrl+Alt+↑", op(MenuOp::Media(MediaOp::Louder))));
        rows.push(item("소리 줄이기", "Ctrl+Alt+↓", op(MenuOp::Media(MediaOp::Quieter))));
        if let Some(src) = c.src.as_deref().filter(|s| openable(s)) {
            rows.push(item("영상·소리 파일 저장", "", op(MenuOp::Save(src.into()))));
        }
    }
    if c.editable {
        sep(&mut rows);
        rows.push(item_if("실행 취소", "Ctrl+Z", op(MenuOp::Edit(EditOp::Undo)), c.can_undo));
        rows.push(item_if("다시 실행", "Ctrl+Shift+Z", op(MenuOp::Edit(EditOp::Redo)), c.can_redo));
        rows.push(Row::Sep);
        rows.push(item_if("잘라내기", "Ctrl+X", op(MenuOp::Edit(EditOp::Cut)), c.can_cut));
        rows.push(item_if("복사", "Ctrl+C", op(MenuOp::Edit(EditOp::Copy)), c.can_copy));
        rows.push(item_if("붙여넣기", "Ctrl+V", op(MenuOp::Edit(EditOp::Paste)), c.can_paste));
        rows.push(item("모두 선택", "Ctrl+A", op(MenuOp::Edit(EditOp::SelectAll))));
    } else if !c.selection.trim().is_empty() {
        sep(&mut rows);
        rows.push(item("복사", "Ctrl+C", op(MenuOp::Edit(EditOp::Copy))));
        rows.push(item(format!("‘{}’ 검색", short(&c.selection)), "", op(MenuOp::Search(c.selection.clone()))));
        if c.tab && c.web {
            rows.push(item("AI로 고른 글 번역", "", cmd(Command::TranslateSelection)));
        }
    }
    if !rows.is_empty() {
        return rows;
    }
    // 빈 곳: 페이지 메뉴
    rows.push(item_if(
        "뒤로",
        if cfg!(target_os = "macos") { "Ctrl+[" } else { "Alt+←" },
        op(MenuOp::Back),
        c.can_back,
    ));
    rows.push(item_if(
        "앞으로",
        if cfg!(target_os = "macos") { "Ctrl+]" } else { "Alt+→" },
        op(MenuOp::Forward),
        c.can_forward,
    ));
    rows.push(item("새로고침", "Ctrl+R", op(MenuOp::Reload)));
    if c.tab {
        rows.push(Row::Sep);
        rows.push(item("즐겨찾기에 추가", "Ctrl+D", cmd(Command::AddFavorite(None))));
        if c.web {
            rows.push(item(if c.reading { "읽기 모드 닫기" } else { "읽기 모드" }, "F9", cmd(Command::ToggleReader)));
            if c.translated {
                rows.push(item("번역 원래대로", "", cmd(Command::TranslateRestore)));
            } else {
                rows.push(item("AI로 이 페이지 번역", "", cmd(Command::TranslatePage)));
            }
            rows.push(item("AI로 이 페이지 요약", "", cmd(Command::AiSummarize)));
            rows.push(item("소리 내어 읽기", "", cmd(Command::ReadAloud)));
        }
        rows.push(item("페이지 다크 모드", "Ctrl+Shift+D", cmd(Command::ToggleWebDark)));
        rows.push(item("이 사이트 설정", "", cmd(Command::ToggleSitePanel)));
    }
    if openable(&c.page_url) {
        rows.push(Row::Sep);
        rows.push(item("페이지 주소 복사", "", op(MenuOp::Copy(c.page_url.clone()))));
    }
    rows
}

/// "더 보기" 단추 메뉴: 단축키로 하던 브라우저 기능 모음
pub fn more_rows(on_page: bool, web: bool, reading: bool, focus: bool) -> Vec<Row> {
    let mut rows =
        vec![item("새 탭", "Ctrl+T", Action::NewTab), item("검색·명령", "Ctrl+K", cmd(Command::OpenPalette))];
    if on_page {
        rows.push(item("즐겨찾기에 추가", "Ctrl+D", cmd(Command::AddFavorite(None))));
    }
    rows.push(Row::Sep);
    rows.push(Row::Item {
        label: "다운로드".into(),
        hint: crate::downloads::shortcut_label().into(),
        act: cmd(Command::ToggleDownloads),
        on: true,
    });
    rows.push(item("메모", "Ctrl+Shift+M", cmd(Command::ShowSide(crate::side::SidePane::Notes))));
    rows.push(item("AI", "Ctrl+J", cmd(Command::ToggleAiPanel)));
    if on_page {
        rows.push(Row::Sep);
        if web {
            rows.push(item(if reading { "읽기 모드 닫기" } else { "읽기 모드" }, "F9", cmd(Command::ToggleReader)));
            rows.push(item("AI로 이 페이지 번역", "", cmd(Command::TranslatePage)));
        }
        rows.push(item("페이지 다크 모드", "Ctrl+Shift+D", cmd(Command::ToggleWebDark)));
        rows.push(item("비밀번호 채우기", "Ctrl+Shift+L", cmd(Command::FillLogin(0))));
    }
    rows.push(Row::Sep);
    rows.push(item(if focus { "집중 모드 끄기" } else { "집중 모드" }, "Ctrl+Shift+F", cmd(Command::ToggleFocus)));
    rows.push(item("사이드바 접기·펼치기", "Ctrl+\\", cmd(Command::ToggleSidebar)));
    rows.push(item("메모리 창", "", cmd(Command::ToggleMemoryPanel)));
    rows.push(item("확장", "", cmd(Command::ShowExtensions)));
    rows.push(Row::Sep);
    rows.push(item("설정", "Ctrl+,", cmd(Command::OpenSettings(None))));
    rows.push(item("Eve 정보", "", cmd(Command::ShowAbout)));
    rows
}

pub(crate) fn height(rows: &[Row]) -> f32 {
    PAD * 2.0 + rows.iter().map(|r| if matches!(r, Row::Sep) { SEP } else { ROW }).sum::<f32>()
}

/// 메뉴를 그린다. 카드 자리를 돌려준다 (`out`에 고른 일 또는 `MenuOp::Close`).
/// `sel`은 키보드로 고른 줄 (마우스를 올리면 그 줄로 바뀐다), `keys`면 ↑↓·Enter·Esc를 받는다
pub(crate) fn draw(
    ui: &mut Ui,
    lk: &Look,
    screen: Rect,
    v: &MenuView,
    sel: &mut Option<usize>,
    keys: bool,
    out: &mut Vec<Action>,
) -> Rect {
    let h = height(&v.rows);
    let (card, shown) = crate::fit::place(ui, screen, Id::unique("eve-menu-scroll"), v.at.x, v.at.y, W, h);
    // 덮개: 바깥을 누르면 닫는다 (아래 페이지·단추는 받지 않는다)
    let cover = ui.interact(screen, Id::unique("eve-menu-cover"), Sense::click());
    let p = ui.painter().clone();
    lk.card(&p, shown, radius::float(), Depth::Float);
    let enabled: Vec<usize> =
        v.rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Item { on: true, .. })).map(|(i, _)| i).collect();
    if keys {
        let (down, up, enter, esc) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let pos = sel.and_then(|s| enabled.iter().position(|&e| e == s));
        if down && !enabled.is_empty() {
            *sel = Some(enabled[pos.map_or(0, |p| (p + 1) % enabled.len())]);
        }
        if up && !enabled.is_empty() {
            *sel = Some(enabled[pos.map_or(enabled.len() - 1, |p| (p + enabled.len() - 1) % enabled.len())]);
        }
        if esc {
            out.push(op(MenuOp::Close));
            return shown;
        }
        if enter && let Some(Row::Item { act, on: true, .. }) = sel.and_then(|s| v.rows.get(s)) {
            out.push(act.clone());
            out.push(op(MenuOp::Close));
            return shown;
        }
    }
    let child = crate::fit::clipped(ui, shown);
    let mut y = card.min.y + PAD;
    for (i, row) in v.rows.iter().enumerate() {
        match row {
            Row::Sep => {
                let ly = y + SEP / 2.0;
                p.with_clip_rect(shown).hline(
                    (card.min.x + 10.0)..=(card.max.x - 10.0),
                    ly,
                    egui::Stroke::new(1.0, lk.pal.edge),
                );
                y += SEP;
            }
            Row::Item { label, hint, act, on } => {
                let r = Rect::from_min_size(pos2(card.min.x + PAD, y), vec2(W - PAD * 2.0, ROW));
                y += ROW;
                let resp = child.interact(
                    r,
                    Id::unique(("eve-menu-row", i)),
                    if *on { Sense::click() } else { Sense::hover() },
                );
                if *on && resp.hovered() {
                    *sel = Some(i);
                }
                let cp = child.painter();
                if *on && *sel == Some(i) {
                    cp.rect_filled(r, radius::control(), lk.pal.hover);
                }
                let color = if *on { lk.pal.text } else { lk.pal.text_faint };
                cp.text(pos2(r.min.x + 10.0, r.center().y), Align2::LEFT_CENTER, label, font(13.0), color);
                if !hint.is_empty() {
                    cp.text(
                        pos2(r.max.x - 10.0, r.center().y),
                        Align2::RIGHT_CENTER,
                        hint,
                        font(11.5),
                        lk.pal.text_faint,
                    );
                }
                if *on && resp.clicked() {
                    out.push(act.clone());
                    out.push(op(MenuOp::Close));
                }
            }
        }
    }
    if cover.clicked() || cover.secondary_clicked() {
        let p = ui.input(|i| i.pointer.interact_pos());
        if p.is_none_or(|p| !shown.contains(p)) {
            out.push(op(MenuOp::Close));
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .filter_map(|r| match r {
                Row::Item { label, .. } => Some(label.clone()),
                Row::Sep => None,
            })
            .collect()
    }

    fn act_of<'a>(rows: &'a [Row], label: &str) -> Option<&'a Action> {
        rows.iter().find_map(|r| match r {
            Row::Item { label: l, act, .. } if l == label => Some(act),
            _ => None,
        })
    }

    #[test]
    fn empty_spot_gives_the_page_menu() {
        let c =
            PageCtx { tab: true, web: true, can_back: true, page_url: "https://a.com/x".into(), ..Default::default() };
        let rows = page_rows(&c);
        let l = labels(&rows);
        for want in
            ["뒤로", "앞으로", "새로고침", "즐겨찾기에 추가", "읽기 모드", "AI로 이 페이지 번역", "페이지 주소 복사"]
        {
            assert!(l.iter().any(|x| x == want), "{want} 없음: {l:?}");
        }
        assert!(matches!(&rows[1], Row::Item { on: false, .. }), "앞으로 갈 곳이 없으면 흐리게");
        assert_eq!(act_of(&rows, "페이지 주소 복사"), Some(&op(MenuOp::Copy("https://a.com/x".into()))));
    }

    #[test]
    fn link_menu_offers_new_tab_peek_and_copy_but_not_javascript_links() {
        let c = PageCtx { link: Some("https://b.com/".into()), tab: true, ..Default::default() };
        let rows = page_rows(&c);
        assert_eq!(act_of(&rows, "새 탭에서 링크 열기"), Some(&op(MenuOp::OpenNewTab("https://b.com/".into()))));
        assert_eq!(act_of(&rows, "링크 미리보기 (Peek)"), Some(&cmd(Command::Peek("https://b.com/".into()))));
        assert!(!labels(&rows).contains(&"뒤로".to_string()), "링크 메뉴에는 페이지 메뉴를 섞지 않는다");
        let js = PageCtx { link: Some("javascript:alert(1)".into()), tab: true, ..Default::default() };
        assert!(!labels(&page_rows(&js)).contains(&"새 탭에서 링크 열기".to_string()));
    }

    #[test]
    fn selection_and_input_menus() {
        let sel =
            PageCtx { selection: "러스트  브라우저\n엔진".into(), tab: true, web: true, ..Default::default() };
        let l = labels(&page_rows(&sel));
        assert!(l.contains(&"복사".to_string()));
        assert!(l.contains(&"‘러스트 브라우저 엔진’ 검색".to_string()), "{l:?}");
        assert!(l.contains(&"AI로 고른 글 번역".to_string()));
        let input = PageCtx { editable: true, can_paste: true, ..Default::default() };
        let rows = page_rows(&input);
        let on = |name: &str| rows.iter().any(|r| matches!(r, Row::Item { label, on: true, .. } if label == name));
        assert!(on("붙여넣기") && on("모두 선택"));
        assert!(!on("잘라내기") && !on("실행 취소"), "할 수 없는 편집은 흐리게");
    }

    #[test]
    fn video_menu_has_media_controls() {
        let c = PageCtx { media: Media::Video, src: Some("https://v.com/a.mp4".into()), ..Default::default() };
        let rows = page_rows(&c);
        assert_eq!(act_of(&rows, "화면 속 화면"), Some(&op(MenuOp::Media(MediaOp::Pip))));
        assert_eq!(act_of(&rows, "빠르게 (+0.25배)"), Some(&op(MenuOp::Media(MediaOp::Faster))));
        let img = PageCtx { media: Media::Image, src: Some("https://v.com/a.png".into()), ..Default::default() };
        assert_eq!(act_of(&page_rows(&img), "그림 저장"), Some(&op(MenuOp::Save("https://v.com/a.png".into()))));
    }

    #[test]
    fn more_menu_reaches_every_shortcut_only_feature() {
        let l = labels(&more_rows(true, true, false, false));
        for want in
            ["새 탭", "다운로드", "메모", "AI", "읽기 모드", "페이지 다크 모드", "비밀번호 채우기", "집중 모드", "설정"]
        {
            assert!(l.iter().any(|x| x == want), "{want} 없음: {l:?}");
        }
        let l = labels(&more_rows(false, false, false, true));
        assert!(!l.contains(&"읽기 모드".to_string()) && l.contains(&"집중 모드 끄기".to_string()));
    }

    fn menu_ops(shots: &[crate::chrome::tests::Shot]) -> Vec<Action> {
        shots.iter().flat_map(|s| s.actions.iter().cloned()).collect()
    }

    #[test]
    fn page_menu_runs_by_click_and_keys_and_closes_outside() {
        use crate::chrome::tests::{click_at, frames_tweak};
        let size = egui::vec2(1280.0, 800.0);
        let ctx =
            PageCtx { tab: true, web: true, can_back: true, page_url: "https://a.com/".into(), ..Default::default() };
        let v: &'static MenuView = Box::leak(Box::new(MenuView { at: pos2(1200.0, 700.0), rows: page_rows(&ctx) }));
        let set = move |f: &mut crate::chrome::Frame<'_>| f.page_menu = Some(v);
        let mut st = crate::chrome::ChromeState::default();
        let shots = frames_tweak(size, &mut st, None, None, None, None, vec![vec![]; 2], &set);
        let last = shots.last().unwrap();
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let reload = last.visible("새로고침").expect("새로고침 줄");
        assert!(screen.contains_rect(reload), "화면 오른쪽 아래에서 열어도 화면 안: {reload:?}");
        assert!(last.covers.iter().any(|c| c.contains_rect(screen)), "열린 동안 페이지는 마우스를 받지 않는다");
        let acts = menu_ops(&frames_tweak(size, &mut st, None, None, None, None, click_at(reload.center()), &set));
        assert!(acts.contains(&op(MenuOp::Reload)) && acts.contains(&op(MenuOp::Close)), "{acts:?}");
        // 바깥 클릭은 닫기만
        let acts = menu_ops(&frames_tweak(size, &mut st, None, None, None, None, click_at(pos2(640.0, 100.0)), &set));
        assert_eq!(acts, vec![op(MenuOp::Close)]);
        // ↓ 한 번이면 첫 줄(뒤로), Enter로 실행
        let key = |k, pressed| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut st = crate::chrome::ChromeState::default();
        let keys = vec![
            vec![],
            vec![key(Key::ArrowDown, true)],
            vec![key(Key::ArrowDown, false)],
            vec![key(Key::Enter, true)],
            vec![key(Key::Enter, false)],
        ];
        let acts = menu_ops(&frames_tweak(size, &mut st, None, None, None, None, keys, &set));
        assert!(acts.contains(&op(MenuOp::Back)), "{acts:?}");
        let esc = vec![vec![], vec![key(Key::Escape, true)], vec![key(Key::Escape, false)]];
        let acts = menu_ops(&frames_tweak(size, &mut st, None, None, None, None, esc, &set));
        assert_eq!(acts, vec![op(MenuOp::Close)]);
    }
}
