//! 다운로드 버튼과 패널 (계획 4).
//!
//! - 버튼: 이번 실행에서 다운로드가 있었을 때만 보인다. 받는 중이면 둘레에 진행 고리, 다 받았는데 아직 안 봤으면 점 하나
//! - 패널: 버튼 근처에 붙는 카드. 최근 8개, 받는 중인 것은 일시정지·취소 버튼이 늘 보이고 끝난 것은 마우스를 올리면 보인다

use egui::{Align2, Color32, CornerRadius, Id, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::backdrop::{Depth, Look};
use crate::chrome::{Action, ChromeState};
use crate::command::Command;
use crate::icons::{self, Icon};
use crate::tokens::{lerp, motion, radius};

/// 패널에 보이는 최대 줄 수 (나머지는 "외 N개")
pub const MAX_ROWS: usize = 8;
const ROW_H: f32 = 52.0;
const PANEL_W: f32 = 380.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DlStatus {
    Running,
    Paused,
    Done,
    Canceled,
    Failed,
    Interrupted,
}

/// 다운로드 하나에 할 일 (`Command::Download`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DlOp {
    Pause,
    Resume,
    Cancel,
    Retry,
    Open,
    Reveal,
    Remove,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DownloadView {
    pub name: String,
    pub status: DlStatus,
    pub received: u64,
    pub total: Option<u64>,
    /// 초당 바이트
    pub speed: u64,
    /// 남은 시간 (초)
    pub eta: Option<u64>,
    /// 실행·설치 파일 (패널에서 바로 열지 않는다)
    pub risky: bool,
    /// 받은 파일이 아직 있는가 (끝난 것만 의미가 있다)
    pub file_exists: bool,
}

/// 앱이 채워 주는 다운로드 정보 (최근 것이 앞, 앱 목록과 같은 순서)
#[derive(Clone, Debug, PartialEq)]
pub struct DownloadsView {
    pub items: Vec<DownloadView>,
    /// 패널에 보이지 않는 나머지 수
    pub more: usize,
    /// 받는 중인 것 전체의 진행 (크기를 모르면 None)
    pub progress: Option<f32>,
    pub running: usize,
    /// 버튼을 보일지 (이번 실행에서 다운로드가 있었을 때)
    pub show_button: bool,
    /// 다 받았는데 아직 패널을 열어 보지 않았다
    pub unseen: bool,
    /// 다운로드 폴더 (도움말에 보인다)
    pub folder: String,
}

/// "1.2 MB/s", "340 KB/s"
pub fn fmt_speed(b: u64) -> String {
    format!("{}/s", fmt_size(b))
}

/// "900 B", "5 KB", "1.5 MB", "40 MB", "1.5 GB"
pub fn fmt_size(b: u64) -> String {
    const K: f64 = 1024.0;
    let x = b as f64;
    if x < K {
        format!("{b} B")
    } else if x < K * K {
        format!("{:.0} KB", x / K)
    } else if x < K * K * K {
        let mb = x / (K * K);
        if mb < 10.0 { format!("{mb:.1} MB") } else { format!("{mb:.0} MB") }
    } else {
        format!("{:.1} GB", x / (K * K * K))
    }
}

/// "14초", "3분", "1시간 5분"
pub fn fmt_eta(s: u64) -> String {
    if s < 60 {
        format!("{s}초")
    } else if s < 3600 {
        format!("{}분", s.div_ceil(60))
    } else {
        let (h, m) = (s / 3600, (s % 3600) / 60);
        if m == 0 { format!("{h}시간") } else { format!("{h}시간 {m}분") }
    }
}

/// 이름 아래 한 줄: 진행이나 상태
pub fn subline(v: &DownloadView) -> String {
    let amount = match v.total {
        Some(t) => format!("{} / {}", fmt_size(v.received), fmt_size(t)),
        None => fmt_size(v.received),
    };
    match v.status {
        DlStatus::Running => {
            let mut s = amount;
            if v.speed > 0 {
                s += &format!(" · {}", fmt_speed(v.speed));
            }
            if let Some(e) = v.eta {
                s += &format!(" · {} 남음", fmt_eta(e));
            }
            s
        }
        DlStatus::Paused => format!("일시정지 · {amount}"),
        DlStatus::Done if !v.file_exists => "파일 없음".into(),
        DlStatus::Done if v.risky => format!("{} · 실행 파일, 믿을 수 있는 곳인지 확인하세요", fmt_size(v.received)),
        DlStatus::Done => fmt_size(v.received),
        DlStatus::Failed => "받지 못함".into(),
        DlStatus::Interrupted => "중단됨".into(),
        DlStatus::Canceled => "취소함".into(),
    }
}

/// 확장자 배지 글자 (최대 4자, 대문자). 확장자가 없으면 빈 글
pub fn badge(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => {
            ext.chars().take(4).collect::<String>().to_uppercase()
        }
        _ => String::new(),
    }
}

fn caution(lk: &Look) -> Color32 {
    if lk.dark { Color32::from_rgb(0xE8, 0xB0, 0x4A) } else { Color32::from_rgb(0xA8, 0x6A, 0x00) }
}

pub(crate) fn shortcut_label() -> &'static str {
    if cfg!(target_os = "macos") { "⌘⇧J" } else { "Ctrl+Shift+J" }
}

/// 다운로드 버튼 (32×32). 받는 중이면 둘레에 진행 고리. 눌렸으면 true
pub(crate) fn button(ui: &mut Ui, lk: &Look, r: Rect, v: &DownloadsView, open: bool) -> bool {
    let id = Id::unique(("eve-dl-toggle", r.min.x as i32, r.min.y as i32));
    let resp = ui.interact(r, id, Sense::click());
    let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), motion::color());
    let t = ui.ctx().animate_bool_with_time(id.with("on"), open, motion::short());
    let p = ui.painter();
    p.rect_filled(
        r,
        radius::control(),
        lerp(lerp(Color32::TRANSPARENT, lk.hover, h), lk.accent.gamma_multiply(0.22), t),
    );
    let busy = v.running > 0;
    let color = if busy || open { lk.accent } else { lerp(lk.text_dim, lk.text, h) };
    icons::paint(p, Rect::from_center_size(r.center(), vec2(16.0, 16.0)), Icon::Download, color);
    if busy {
        let c = r.center();
        let rad = 13.0;
        p.circle_stroke(c, rad, Stroke::new(2.0_f32, lk.hover));
        // 크기를 알면 진행만큼, 모르면 받은 양에 따라 도는 짧은 호 (계속 다시 그리지 않아도 움직인다)
        let (start, sweep) = match v.progress {
            Some(f) => (-std::f32::consts::FRAC_PI_2, f.clamp(0.02, 1.0) * std::f32::consts::TAU),
            None => {
                let turn = v.items.iter().filter(|i| i.status == DlStatus::Running).map(|i| i.received).sum::<u64>();
                ((turn / (256 * 1024)) as f32 * 0.6, std::f32::consts::FRAC_PI_2)
            }
        };
        let pts: Vec<egui::Pos2> = (0..=32)
            .map(|k| {
                let a = start + sweep * k as f32 / 32.0;
                pos2(c.x + rad * a.cos(), c.y + rad * a.sin())
            })
            .collect();
        p.add(Shape::line(pts, Stroke::new(2.0_f32, lk.accent)));
    } else if v.unseen {
        p.circle_filled(pos2(r.max.x - 7.0, r.min.y + 7.0), 3.5, lk.accent);
    }
    let tip = if busy {
        format!("다운로드 {}개 받는 중 ({})", v.running, shortcut_label())
    } else {
        format!("다운로드 ({})", shortcut_label())
    };
    resp.on_hover_text(tip).clicked()
}

/// 패널 자리: 레일 버튼이면 오른쪽에, 위쪽이면 아래에, 아래쪽이면 위에 붙인다. 화면 밖으로 나가지 않는다
pub(crate) fn place(screen: Rect, anchor: Rect, w: f32, h: f32) -> Rect {
    let gap = 6.0;
    let anchor = if anchor.is_positive() {
        anchor
    } else {
        // 버튼이 없을 때 (단축키로 열었다): 오른쪽 위
        Rect::from_min_size(pos2(screen.max.x - 24.0, screen.min.y + 24.0), vec2(0.0, 0.0))
    };
    let (x, y) = if anchor.max.x < screen.min.x + 96.0 {
        (anchor.max.x + gap, anchor.min.y)
    } else {
        let x = if anchor.center().x > screen.center().x { anchor.max.x - w } else { anchor.min.x };
        let y = if anchor.center().y < screen.center().y { anchor.max.y + gap } else { anchor.min.y - gap - h };
        (x, y)
    };
    let x = x.clamp(screen.min.x + 8.0, (screen.max.x - 8.0 - w).max(screen.min.x + 8.0));
    let y = y.clamp(screen.min.y + 8.0, (screen.max.y - 8.0 - h).max(screen.min.y + 8.0));
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// 작은 둥근 아이콘 버튼 (줄 안)
fn mini(ui: &mut Ui, lk: &Look, r: Rect, icon: Icon, tip: &str, key: (usize, &str)) -> bool {
    let resp = ui.interact(r, Id::unique(("eve-dl-mini", key.0, key.1)), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(13), lk.selected);
    }
    icons::paint(p, r.shrink(6.0), icon, if resp.hovered() { lk.text } else { lk.text_dim });
    resp.on_hover_text(tip).clicked()
}

/// 다운로드 패널. 열려 있으면 카드 자리, 닫기를 누르면 None
pub(crate) fn panel(
    ui: &mut Ui,
    lk: &Look,
    st: &ChromeState,
    v: &DownloadsView,
    out: &mut Vec<Action>,
) -> Option<Rect> {
    let screen = lk.screen;
    let w = PANEL_W.min(screen.width() - 16.0);
    let fixed = 48.0 + 60.0 + if v.more > 0 { 22.0 } else { 0.0 };
    let fit = (((screen.height() - 16.0 - fixed) / ROW_H).floor().max(1.0)) as usize;
    let rows = v.items.len().min(MAX_ROWS).min(fit);
    let hidden = v.more + v.items.len() - rows;
    let list_h = if rows == 0 { ROW_H } else { rows as f32 * ROW_H };
    let h = 48.0 + list_h + if hidden > 0 { 22.0 } else { 0.0 } + 60.0;
    let card = place(screen, st.dl_anchor, w, h);
    let p = ui.painter().clone();
    lk.card(&p, card, radius::float(), Depth::Float);
    let _blocker = ui.interact(card, Id::unique("eve-dl-card"), Sense::click());

    let pad = 16.0;
    p.text(
        pos2(card.min.x + pad, card.min.y + 18.0),
        Align2::LEFT_TOP,
        "다운로드",
        crate::tokens::font(13.0),
        lk.text_dim,
    );
    let close = Rect::from_min_size(pos2(card.max.x - 36.0, card.min.y + 12.0), vec2(26.0, 26.0));
    let cr = ui.interact(close, Id::unique("eve-dl-close"), Sense::click());
    if cr.hovered() {
        p.rect_filled(close, 13.0_f32, lk.hover);
    }
    icons::paint(&p, close.shrink(7.0), Icon::Close, lk.text_dim);
    if cr.on_hover_text("닫기 (Esc)").clicked() {
        return None;
    }

    let mut y = card.min.y + 48.0;
    if rows == 0 {
        p.text(
            pos2(card.center().x, y + ROW_H / 2.0),
            Align2::CENTER_CENTER,
            "받은 파일이 없습니다",
            crate::tokens::font(13.0),
            lk.text_faint,
        );
    }
    for (i, d) in v.items.iter().take(rows).enumerate() {
        let row = Rect::from_min_size(pos2(card.min.x + 8.0, y), vec2(w - 16.0, ROW_H - 4.0));
        let id = Id::unique(("eve-dl-row", i));
        let resp = ui.interact(row, id, Sense::click());
        let hov = ui.rect_contains_pointer(row);
        let live = matches!(d.status, DlStatus::Running | DlStatus::Paused);
        let openable = d.status == DlStatus::Done && d.file_exists;
        if hov {
            p.rect_filled(row, CornerRadius::same(radius::control()), lk.hover);
        }
        // 확장자 배지
        let b = Rect::from_min_size(pos2(row.min.x + 8.0, row.center().y - 16.0), vec2(32.0, 32.0));
        let faded = !matches!(d.status, DlStatus::Running | DlStatus::Paused | DlStatus::Done)
            || !d.file_exists && d.status == DlStatus::Done;
        p.rect_filled(b, 8.0_f32, if d.risky { caution(lk).gamma_multiply(0.18) } else { lk.selected });
        p.rect_stroke(b, 8.0_f32, Stroke::new(1.0_f32, lk.edge), StrokeKind::Inside);
        let ext = badge(&d.name);
        if ext.is_empty() {
            icons::paint(&p, b.shrink(8.0), Icon::Download, lk.text_faint);
        } else {
            let size = if ext.chars().count() > 3 { 9.0 } else { 10.0 };
            p.text(
                b.center(),
                Align2::CENTER_CENTER,
                ext,
                crate::tokens::font(size),
                if d.risky { caution(lk) } else { lk.text_dim },
            );
        }
        // 오른쪽 동작 버튼: 받는 중이면 늘, 끝난 것은 마우스를 올렸을 때
        let mut ops: Vec<(Icon, &str, DlOp)> = vec![];
        match d.status {
            DlStatus::Running => {
                ops.extend([(Icon::Pause, "일시정지", DlOp::Pause), (Icon::Close, "취소", DlOp::Cancel)])
            }
            DlStatus::Paused => {
                ops.extend([(Icon::Play, "계속 받기", DlOp::Resume), (Icon::Close, "취소", DlOp::Cancel)])
            }
            _ if hov => {
                if openable {
                    ops.push((Icon::Folder, "폴더에서 보기", DlOp::Reveal));
                } else {
                    ops.push((Icon::Reload, "다시 받기", DlOp::Retry));
                }
                ops.push((Icon::Trash, "목록에서 지우기 (파일은 남는다)", DlOp::Remove));
            }
            _ => {}
        }
        let mut bx = row.max.x - 8.0;
        let mut clicked_op = false;
        for (icon, tip, op) in ops.iter().rev() {
            bx -= 26.0;
            let r = Rect::from_min_size(pos2(bx, row.center().y - 13.0), vec2(26.0, 26.0));
            if mini(ui, lk, r, *icon, tip, (i, tip)) {
                out.push(Action::Command(Command::Download(i, *op)));
                clicked_op = true;
            }
            bx -= 2.0;
        }
        // 이름·부제·진행 막대
        let tx = b.max.x + 10.0;
        let text_r = Rect::from_min_max(pos2(tx, row.min.y), pos2(bx - 6.0, row.max.y));
        let name_color = if faded { lk.text_faint } else { lk.text };
        p.with_clip_rect(text_r).text(
            pos2(tx, row.min.y + 8.0),
            Align2::LEFT_TOP,
            &d.name,
            crate::tokens::font(13.0),
            name_color,
        );
        let sub = subline(d);
        let sub_color =
            if d.risky && d.status == DlStatus::Done && d.file_exists { caution(lk) } else { lk.text_faint };
        p.with_clip_rect(text_r).text(
            pos2(tx, row.min.y + 27.0),
            Align2::LEFT_TOP,
            sub,
            crate::tokens::font(11.0),
            sub_color,
        );
        if live {
            let bar = Rect::from_min_size(pos2(tx, row.max.y - 5.0), vec2((text_r.max.x - tx).max(0.0), 3.0));
            p.rect_filled(bar, 1.5_f32, lk.selected);
            if let Some(t) = d.total.filter(|t| *t > 0) {
                let f = (d.received as f32 / t as f32).clamp(0.0, 1.0);
                let c = if d.status == DlStatus::Paused { lk.text_faint } else { lk.accent };
                p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * f, bar.height())), 1.5_f32, c);
            }
        }
        if !clicked_op && resp.clicked() && openable {
            // 실행 파일은 바로 열지 않고 폴더에서 보인다
            out.push(Action::Command(Command::Download(i, if d.risky { DlOp::Reveal } else { DlOp::Open })));
        }
        if openable && hov && !clicked_op {
            resp.on_hover_text(if d.risky { "눌러서 폴더에서 보기" } else { "눌러서 열기" });
        }
        y += ROW_H;
    }
    if rows == 0 {
        y += ROW_H;
    }
    if hidden > 0 {
        p.text(
            pos2(card.min.x + pad, y + 2.0),
            Align2::LEFT_TOP,
            format!("외 {hidden}개"),
            crate::tokens::font(11.0),
            lk.text_faint,
        );
    }

    // 아래: 폴더 열기, 끝난 항목 지우기
    let by = card.max.y - 16.0 - 28.0;
    let any_finished = v.items.iter().any(|d| !matches!(d.status, DlStatus::Running | DlStatus::Paused)) || v.more > 0;
    let buttons =
        [("폴더 열기", true, Command::OpenDownloadFolder), ("끝난 항목 지우기", any_finished, Command::ClearDownloads)];
    let mut bx = card.min.x + pad;
    for (label, enabled, cmd) in buttons {
        let g = p.layout_no_wrap(label.to_string(), crate::tokens::font(12.0), lk.text);
        let b = Rect::from_min_size(pos2(bx, by), vec2(g.size().x + 20.0, 28.0));
        let r = ui.interact(b, Id::unique(("eve-dl-btn", label)), Sense::click());
        p.rect_filled(b, 14.0_f32, if r.hovered() && enabled { lk.selected } else { lk.hover });
        p.galley(
            pos2(b.min.x + 10.0, b.center().y - g.size().y / 2.0),
            g,
            if enabled { lk.text } else { lk.text_faint },
        );
        let r = if label == "폴더 열기" && !v.folder.is_empty() { r.on_hover_text(&v.folder) } else { r };
        if r.clicked() && enabled {
            out.push(Action::Command(cmd));
        }
        bx = b.max.x + 8.0;
    }
    Some(card)
}

#[cfg(test)]
pub(crate) mod tests {
    /// 버튼이 보이는 다운로드 정보 (다른 모듈의 시험에서도 쓴다)
    pub(crate) fn shown_view() -> DownloadsView {
        DownloadsView {
            items: vec![],
            more: 0,
            progress: None,
            running: 0,
            show_button: true,
            unseen: false,
            folder: String::new(),
        }
    }

    use super::*;

    fn view(status: DlStatus) -> DownloadView {
        DownloadView {
            name: "a.zip".into(),
            status,
            received: 12 * 1024 * 1024,
            total: Some(40 * 1024 * 1024),
            speed: 1_258_291,
            eta: Some(14),
            risky: false,
            file_exists: true,
        }
    }

    #[test]
    fn fmt_helpers() {
        assert_eq!(fmt_speed(1_258_291), "1.2 MB/s");
        assert_eq!(fmt_speed(348_160), "340 KB/s");
        assert_eq!(fmt_speed(500), "500 B/s");
        assert_eq!(fmt_eta(14), "14초");
        assert_eq!(fmt_eta(180), "3분");
        assert_eq!(fmt_eta(90), "2분");
        assert_eq!(fmt_eta(3900), "1시간 5분");
        assert_eq!(fmt_eta(7200), "2시간");
        assert_eq!(fmt_size(900), "900 B");
        assert_eq!(fmt_size(5 * 1024), "5 KB");
        assert_eq!(fmt_size(1536 * 1024), "1.5 MB");
        assert_eq!(fmt_size(40 * 1024 * 1024), "40 MB");
        assert_eq!(fmt_size(3 * 1024 * 1024 * 1024 / 2), "1.5 GB");
    }

    #[test]
    fn subline_states() {
        assert_eq!(subline(&view(DlStatus::Running)), "12 MB / 40 MB · 1.2 MB/s · 14초 남음");
        let mut v = view(DlStatus::Running);
        v.total = None;
        v.eta = None;
        assert_eq!(subline(&v), "12 MB · 1.2 MB/s");
        assert_eq!(subline(&view(DlStatus::Paused)), "일시정지 · 12 MB / 40 MB");
        let mut done = view(DlStatus::Done);
        done.received = 40 * 1024 * 1024;
        assert_eq!(subline(&done), "40 MB");
        done.risky = true;
        assert_eq!(subline(&done), "40 MB · 실행 파일, 믿을 수 있는 곳인지 확인하세요");
        done.file_exists = false;
        assert_eq!(subline(&done), "파일 없음");
        assert_eq!(subline(&view(DlStatus::Failed)), "받지 못함");
        assert_eq!(subline(&view(DlStatus::Interrupted)), "중단됨");
        assert_eq!(subline(&view(DlStatus::Canceled)), "취소함");
    }

    #[test]
    fn extension_badge_is_short_and_upper() {
        assert_eq!(badge("report.pdf"), "PDF");
        assert_eq!(badge("x.AppImage"), "APPI");
        assert_eq!(badge("README"), "");
        assert_eq!(badge(".bashrc"), "");
    }
}
