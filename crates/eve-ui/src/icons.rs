//! 선 아이콘: 24 격자, 굵기 1.75, 둥근 끝 (`docs/design.md` 10.4).
//! 글자 기호(◐ ⚙ ⌕)는 글꼴마다 모양이 달라 쓰지 않는다.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Search,
    Plus,
    Close,
    Expand,
    Collapse,
    LayoutTop,
    LayoutSide,
    /// 집중 모드: 네 모서리 괄호
    Focus,
    /// 테마: 반쯤 채운 원
    Theme,
    /// 공간: 겹친 두 카드
    Spaces,
    /// 편집: 연필
    Edit,
    /// 타일: 나뉜 사각형
    Split,
    /// 광고 차단: 방패
    Shield,
    /// 비밀번호: 열쇠
    Key,
    /// 다크 모드: 초승달
    Moon,
    /// AI: 네 갈래 반짝임
    Sparkle,
    /// 설정: 톱니 (원 + 짧은 살 6개)
    Gear,
    /// 메뉴 (더 보기): 가로 점 세 개
    More,
    /// 보내기: 위쪽 화살표
    Send,
    /// 멈추기: 둥근 사각형
    Stop,
    /// 지우기: 휴지통
    Trash,
    /// 확장: 퍼즐 조각
    Puzzle,
    /// 소리 나는 탭: 스피커와 물결
    Speaker,
    /// 소리 끈 탭: 스피커와 X
    Muted,
    /// 다운로드: 아래 화살표와 받침
    Download,
    /// 폴더
    Folder,
    /// 일시정지: 두 막대
    Pause,
    /// 재생·계속: 세모
    Play,
    /// 별 (확장 아이콘)
    Star,
    /// 번개 (확장 아이콘)
    Bolt,
    /// 목록: 세 줄과 점 (확장 아이콘)
    List,
    /// 시계 (확장 아이콘)
    Clock,
    /// 메모: 접힌 종이 (확장 아이콘)
    Note,
}

/// 24×24 좌표를 `rect` 안으로 옮긴다.
fn map(rect: Rect, x: f32, y: f32) -> Pos2 {
    let s = rect.width().min(rect.height()) / 24.0;
    let o = rect.center() - egui::vec2(12.0 * s, 12.0 * s);
    pos2(o.x + x * s, o.y + y * s)
}

fn poly(p: &Painter, rect: Rect, pts: &[(f32, f32)], stroke: Stroke) {
    let pts: Vec<Pos2> = pts.iter().map(|&(x, y)| map(rect, x, y)).collect();
    p.add(Shape::line(pts, stroke));
}

pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height()) / 24.0;
    let stroke = Stroke::new(1.75 * s, color);
    match icon {
        Icon::Back => {
            poly(p, rect, &[(19.0, 12.0), (5.0, 12.0)], stroke);
            poly(p, rect, &[(11.0, 6.0), (5.0, 12.0), (11.0, 18.0)], stroke);
        }
        Icon::Forward => {
            poly(p, rect, &[(5.0, 12.0), (19.0, 12.0)], stroke);
            poly(p, rect, &[(13.0, 6.0), (19.0, 12.0), (13.0, 18.0)], stroke);
        }
        Icon::Reload => {
            let c = map(rect, 12.0, 12.0);
            let r = 7.0 * s;
            let arc: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = (-40.0 + i as f32 * 14.0_f32).to_radians();
                    pos2(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            p.add(Shape::line(arc, stroke));
            poly(p, rect, &[(19.0, 4.5), (18.6, 8.6), (14.5, 8.2)], stroke);
        }
        Icon::Speaker | Icon::Muted => {
            poly(
                p,
                rect,
                &[(4.0, 9.5), (7.5, 9.5), (12.0, 5.5), (12.0, 18.5), (7.5, 14.5), (4.0, 14.5), (4.0, 9.5)],
                stroke,
            );
            if icon == Icon::Speaker {
                poly(p, rect, &[(15.0, 9.5), (16.2, 12.0), (15.0, 14.5)], stroke);
                poly(p, rect, &[(17.8, 7.0), (20.0, 12.0), (17.8, 17.0)], stroke);
            } else {
                poly(p, rect, &[(15.5, 9.5), (20.5, 14.5)], stroke);
                poly(p, rect, &[(20.5, 9.5), (15.5, 14.5)], stroke);
            }
        }
        Icon::Close => {
            poly(p, rect, &[(6.0, 6.0), (18.0, 18.0)], stroke);
            poly(p, rect, &[(18.0, 6.0), (6.0, 18.0)], stroke);
        }
        Icon::Search => {
            p.circle_stroke(map(rect, 11.0, 11.0), 6.0 * s, stroke);
            poly(p, rect, &[(15.5, 15.5), (20.0, 20.0)], stroke);
        }
        Icon::Plus => {
            poly(p, rect, &[(12.0, 5.0), (12.0, 19.0)], stroke);
            poly(p, rect, &[(5.0, 12.0), (19.0, 12.0)], stroke);
        }
        Icon::Expand => poly(p, rect, &[(10.0, 7.0), (15.0, 12.0), (10.0, 17.0)], stroke),
        Icon::Collapse => poly(p, rect, &[(14.0, 7.0), (9.0, 12.0), (14.0, 17.0)], stroke),
        Icon::LayoutTop => {
            p.rect_stroke(
                Rect::from_min_max(map(rect, 3.5, 5.0), map(rect, 20.5, 19.0)),
                2.5 * s,
                stroke,
                egui::StrokeKind::Middle,
            );
            poly(p, rect, &[(3.5, 9.5), (20.5, 9.5)], stroke);
        }
        Icon::LayoutSide => {
            p.rect_stroke(
                Rect::from_min_max(map(rect, 3.5, 5.0), map(rect, 20.5, 19.0)),
                2.5 * s,
                stroke,
                egui::StrokeKind::Middle,
            );
            poly(p, rect, &[(9.0, 5.0), (9.0, 19.0)], stroke);
        }
        Icon::Focus => {
            for (a, b, c) in [
                ((4.0, 9.0), (4.0, 4.0), (9.0, 4.0)),
                ((15.0, 4.0), (20.0, 4.0), (20.0, 9.0)),
                ((20.0, 15.0), (20.0, 20.0), (15.0, 20.0)),
                ((9.0, 20.0), (4.0, 20.0), (4.0, 15.0)),
            ] {
                poly(p, rect, &[a, b, c], stroke);
            }
        }
        Icon::Theme => {
            let c = map(rect, 12.0, 12.0);
            let r = 8.0 * s;
            p.circle_stroke(c, r, stroke);
            let half: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = (-90.0 + i as f32 * 180.0 / 16.0_f32).to_radians();
                    pos2(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            p.add(Shape::convex_polygon(half, color, Stroke::NONE));
        }
        Icon::Spaces => {
            p.rect_stroke(
                Rect::from_min_max(map(rect, 8.0, 4.0), map(rect, 20.0, 15.0)),
                2.5 * s,
                stroke,
                egui::StrokeKind::Middle,
            );
            poly(p, rect, &[(16.0, 18.0), (16.0, 20.0), (4.0, 20.0), (4.0, 9.0), (6.0, 9.0)], stroke);
        }
        Icon::Edit => {
            poly(p, rect, &[(5.0, 19.0), (5.5, 15.5), (15.5, 5.5), (18.5, 8.5), (8.5, 18.5), (5.0, 19.0)], stroke);
            poly(p, rect, &[(13.5, 7.5), (16.5, 10.5)], stroke);
        }
        Icon::Split => {
            p.rect_stroke(
                Rect::from_min_max(map(rect, 3.5, 5.0), map(rect, 20.5, 19.0)),
                2.5 * s,
                stroke,
                egui::StrokeKind::Middle,
            );
            poly(p, rect, &[(12.0, 5.0), (12.0, 19.0)], stroke);
        }
        Icon::Shield => {
            poly(
                p,
                rect,
                &[
                    (12.0, 3.5),
                    (19.0, 6.0),
                    (19.0, 11.5),
                    (17.5, 15.5),
                    (12.0, 20.5),
                    (6.5, 15.5),
                    (5.0, 11.5),
                    (5.0, 6.0),
                    (12.0, 3.5),
                ],
                stroke,
            );
        }
        Icon::Key => {
            p.circle_stroke(map(rect, 8.0, 15.5), 4.0 * s, stroke);
            poly(p, rect, &[(11.0, 12.5), (19.5, 4.0)], stroke);
            poly(p, rect, &[(16.5, 7.0), (19.0, 9.5)], stroke);
        }
        Icon::Moon => {
            // 큰 원에서 작은 원을 뺀 초승달 (점 여러 개로 바깥 호와 안쪽 호를 잇는다)
            let c = map(rect, 12.0, 12.0);
            let r = 7.5 * s;
            let inner = map(rect, 15.5, 8.5);
            let ri = 6.0 * s;
            let mut pts: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = (40.0 + i as f32 * 12.0_f32).to_radians();
                    pos2(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            let back: Vec<Pos2> = (0..=16)
                .rev()
                .map(|i| {
                    let a = (100.0 + i as f32 * 9.0_f32).to_radians();
                    pos2(inner.x + ri * a.cos(), inner.y + ri * a.sin())
                })
                .collect();
            pts.extend(back);
            pts.push(pts[0]);
            p.add(Shape::line(pts, stroke));
        }
        Icon::Sparkle => {
            // 오목한 네 갈래 별 (가운데로 휘어 들어가는 선)
            let c = map(rect, 12.0, 12.0);
            let mut pts = Vec::new();
            for k in 0..4 {
                let a = (k as f32 * 90.0_f32 - 90.0).to_radians();
                let tip = pos2(c.x + 8.5 * s * a.cos(), c.y + 8.5 * s * a.sin());
                let b = a + std::f32::consts::FRAC_PI_4;
                let waist = pos2(c.x + 2.2 * s * b.cos(), c.y + 2.2 * s * b.sin());
                pts.push(tip);
                pts.push(waist);
            }
            pts.push(pts[0]);
            p.add(Shape::line(pts, stroke));
            p.circle_filled(map(rect, 19.0, 5.0), 1.3 * s, color);
        }
        Icon::Gear => {
            let c = map(rect, 12.0, 12.0);
            p.circle_stroke(c, 3.0 * s, stroke);
            p.circle_stroke(c, 6.5 * s, stroke);
            for k in 0..6 {
                let a = (k as f32 * 60.0_f32).to_radians();
                let a0 = pos2(c.x + 6.5 * s * a.cos(), c.y + 6.5 * s * a.sin());
                let a1 = pos2(c.x + 9.0 * s * a.cos(), c.y + 9.0 * s * a.sin());
                p.line_segment([a0, a1], stroke);
            }
        }
        Icon::More => {
            for x in [6.0, 12.0, 18.0] {
                p.circle_filled(map(rect, x, 12.0), 1.7 * s, color);
            }
        }
        Icon::Send => {
            poly(p, rect, &[(12.0, 19.0), (12.0, 5.0)], stroke);
            poly(p, rect, &[(6.0, 11.0), (12.0, 5.0), (18.0, 11.0)], stroke);
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_min_max(map(rect, 7.0, 7.0), map(rect, 17.0, 17.0)), 2.0 * s, color);
        }
        Icon::Trash => {
            poly(p, rect, &[(4.5, 7.0), (19.5, 7.0)], stroke);
            poly(p, rect, &[(9.5, 7.0), (9.5, 4.5), (14.5, 4.5), (14.5, 7.0)], stroke);
            poly(p, rect, &[(6.5, 7.0), (7.5, 19.5), (16.5, 19.5), (17.5, 7.0)], stroke);
            poly(p, rect, &[(10.5, 11.0), (10.5, 16.0)], stroke);
            poly(p, rect, &[(13.5, 11.0), (13.5, 16.0)], stroke);
        }
        Icon::Download => {
            poly(p, rect, &[(12.0, 4.0), (12.0, 15.0)], stroke);
            poly(p, rect, &[(7.0, 10.5), (12.0, 15.5), (17.0, 10.5)], stroke);
            poly(p, rect, &[(5.0, 19.5), (19.0, 19.5)], stroke);
        }
        Icon::Folder => {
            poly(
                p,
                rect,
                &[(3.5, 7.0), (3.5, 18.5), (20.5, 18.5), (20.5, 8.5), (11.5, 8.5), (9.5, 6.0), (3.5, 6.0), (3.5, 7.0)],
                stroke,
            );
        }
        Icon::Pause => {
            poly(p, rect, &[(8.5, 4.5), (8.5, 19.5)], stroke);
            poly(p, rect, &[(15.5, 4.5), (15.5, 19.5)], stroke);
        }
        Icon::Play => {
            poly(p, rect, &[(8.0, 5.5), (18.5, 12.0), (8.0, 18.5), (8.0, 5.5)], stroke);
        }
        Icon::Star => {
            let pts: Vec<(f32, f32)> = (0..=10)
                .map(|k| {
                    let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
                    let r = if k % 2 == 0 { 8.5 } else { 3.8 };
                    (12.0 + r * a.cos(), 12.8 + r * a.sin())
                })
                .collect();
            poly(p, rect, &pts, stroke);
        }
        Icon::Bolt => {
            poly(
                p,
                rect,
                &[(13.5, 3.5), (6.5, 13.5), (11.5, 13.5), (10.5, 20.5), (17.5, 10.5), (12.5, 10.5), (13.5, 3.5)],
                stroke,
            );
        }
        Icon::List => {
            for y in [7.0, 12.0, 17.0] {
                p.circle_filled(map(rect, 5.5, y), 1.1 * s, color);
                poly(p, rect, &[(9.0, y), (19.5, y)], stroke);
            }
        }
        Icon::Clock => {
            p.circle_stroke(map(rect, 12.0, 12.0), 8.0 * s, stroke);
            poly(p, rect, &[(12.0, 7.5), (12.0, 12.0), (15.5, 14.0)], stroke);
        }
        Icon::Note => {
            poly(p, rect, &[(6.0, 4.5), (14.5, 4.5), (18.5, 8.5), (18.5, 19.5), (6.0, 19.5), (6.0, 4.5)], stroke);
            poly(p, rect, &[(14.5, 4.5), (14.5, 8.5), (18.5, 8.5)], stroke);
            poly(p, rect, &[(9.0, 12.5), (15.5, 12.5)], stroke);
            poly(p, rect, &[(9.0, 15.5), (13.5, 15.5)], stroke);
        }
        Icon::Puzzle => {
            // 사각형 몸통 + 위·오른쪽 혹
            poly(p, rect, &[(5.0, 8.0), (10.0, 8.0), (10.0, 6.5)], stroke);
            p.circle_stroke(map(rect, 12.0, 6.0), 2.0 * s, stroke);
            poly(p, rect, &[(14.0, 6.5), (14.0, 8.0), (19.0, 8.0), (19.0, 11.0), (17.5, 11.0)], stroke);
            p.circle_stroke(map(rect, 17.5, 13.0), 2.0 * s, stroke);
            poly(p, rect, &[(17.5, 15.0), (19.0, 15.0), (19.0, 20.0), (5.0, 20.0), (5.0, 8.0)], stroke);
        }
    }
}
