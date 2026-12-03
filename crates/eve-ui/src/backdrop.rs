//! 창 전체를 덮는 배경 그림과 그 위에 뜨는 유리 카드 (`docs/design.md` 9·10.3장).
//!
//! - 배경은 화면을 "꽉 채우게"(cover) 늘려 그린다. 가로세로 비율이 달라도 빈틈이 없다
//! - 유리 카드는 미리 흐리게 만든 배경 텍스처를 카드 자리만큼 잘라 깐다. 매 프레임 흐림 계산이 없다
//! - 카드의 불투명도는 카드 바로 뒤 배경의 밝기로 정한다 (밝은 달 위 카드는 진하게, 어두운 하늘 위는 맑게)

use std::ops::Deref;

use egui::epaint::{RectShape, Vertex};
use egui::{Color32, ColorImage, CornerRadius, Mesh, Painter, Rect, Shadow, Stroke, StrokeKind, TextureHandle, pos2};
use eve_theme::{LumaGrid, Mode, Theme};

use crate::tokens::Palette;
use crate::wallpaper::{self, Image};

/// 유리 카드의 최소 불투명도 (`docs/design.md` 9.3: 30~96%)
const MIN_ALPHA: f64 = 0.30;

/// 배경 그림 한 장과 그 흐린 판. 텍스처는 GPU에 있고, CPU 쪽 픽셀은 만든 뒤 버린다.
pub struct Backdrop {
    wall: TextureHandle,
    blur: TextureHandle,
    /// 원본 가로 / 세로
    aspect: f32,
    grid: LumaGrid,
    theme: Theme,
}

impl Backdrop {
    /// `img`로 배경을 만든다. `theme`은 이 배경에 맞춘 색 (글자 대비 계산에 쓴다).
    /// `blur`: 유리 뒤 흐림 (px, 꾸미기의 "흐림" 값)
    pub fn new(ctx: &egui::Context, img: &Image, theme: Theme, blur: f32) -> Self {
        let mut blurred = wallpaper::blurred(img, blur);
        saturate(&mut blurred.rgba, 1.5);
        let grid = luma_grid(&blurred);
        let opts = egui::TextureOptions::LINEAR;
        let wall = ctx.load_texture(
            "eve-wallpaper",
            ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.rgba),
            opts,
        );
        let blur = ctx.load_texture(
            "eve-wallpaper-blur",
            ColorImage::from_rgba_unmultiplied([blurred.width as usize, blurred.height as usize], &blurred.rgba),
            opts,
        );
        Backdrop { wall, blur, aspect: img.width as f32 / img.height.max(1) as f32, grid, theme }
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// 화면 안의 `r`이 배경 그림의 어느 부분(0~1)에 해당하는지
    fn uv(&self, screen: Rect, r: Rect) -> Rect {
        let sa = screen.width() / screen.height().max(1.0);
        let (uw, uh) = if sa > self.aspect { (1.0, self.aspect / sa) } else { (sa / self.aspect, 1.0) };
        let (u0, v0) = ((1.0 - uw) / 2.0, (1.0 - uh) / 2.0);
        let f = |p: egui::Pos2| {
            pos2(
                u0 + (p.x - screen.min.x) / screen.width().max(1.0) * uw,
                v0 + (p.y - screen.min.y) / screen.height().max(1.0) * uh,
            )
        };
        Rect::from_min_max(f(r.min), f(r.max))
    }

    pub fn paint_background(&self, p: &Painter, screen: Rect) {
        let uv = self.uv(screen, screen);
        p.add(RectShape::filled(screen, CornerRadius::ZERO, Color32::WHITE).with_texture(self.wall.id(), uv));
    }

    /// 사각형 하나 안에만 배경 그림을 그린다 (모서리 둥글게). 창 전체 기준 좌표를 그대로 써서 유리 카드와 맞는다
    pub fn paint_in(&self, p: &Painter, screen: Rect, r: Rect, radius: f32) {
        let uv = self.uv(screen, r);
        p.add(RectShape::filled(r, CornerRadius::same(radius as u8), Color32::WHITE).with_texture(self.wall.id(), uv));
    }

    /// 카드 뒤 배경에서 글자가 읽히는 가장 낮은 불투명도
    pub fn alpha_behind(&self, screen: Rect, r: Rect) -> f32 {
        let uv = self.uv(screen, r);
        let region =
            eve_theme::Rect { x: uv.min.x as f64, y: uv.min.y as f64, w: uv.width() as f64, h: uv.height() as f64 };
        let worst = self.grid.region_worst(region, self.theme.mode);
        eve_theme::alpha_for(&self.theme, worst, MIN_ALPHA) as f32
    }

    /// 사각형 `r`의 둥근 모서리 바깥을 배경으로 덮는다. 모서리가 없는 웹 페이지 화면을 둥글게 보이게 한다.
    pub fn round_corners(&self, p: &Painter, screen: Rect, r: Rect, radius: f32) {
        let mut mesh = Mesh::with_texture(self.wall.id());
        corner_mesh(&mut mesh, r, radius, |pt| {
            let uv = self.uv(screen, Rect::from_min_max(pt, pt));
            uv.min
        });
        p.add(mesh);
    }
}

/// 창 유리: 유리 카드 안에 비칠 흐린 바탕화면. 창이 화면(모니터)의 어디에 있는지 알아야 맞게 비친다
pub struct Desk {
    tex: TextureHandle,
    /// 모니터 크기 (논리 px)
    pub monitor: egui::Vec2,
    /// 모니터 기준 창 안쪽 왼쪽 위 (논리 px). 창을 옮기면 앱이 고친다
    pub origin: egui::Pos2,
}

impl Desk {
    /// `img`는 모니터 비율로 잘라 둔 바탕화면 그림
    pub fn new(ctx: &egui::Context, img: &Image, monitor: egui::Vec2) -> Desk {
        let blurred = wallpaper::blurred(img, 28.0);
        let tex = ctx.load_texture(
            "eve-desktop",
            egui::ColorImage::from_rgba_unmultiplied([blurred.width as usize, blurred.height as usize], &blurred.rgba),
            egui::TextureOptions::LINEAR,
        );
        Desk { tex, monitor, origin: egui::Pos2::ZERO }
    }

    /// 창 안의 사각형 → 바탕화면 그림의 uv
    fn uv(&self, r: Rect) -> Rect {
        let m = self.monitor.max(egui::vec2(1.0, 1.0));
        let a = self.origin + r.min.to_vec2();
        let b = self.origin + r.max.to_vec2();
        Rect::from_min_max(pos2(a.x / m.x, a.y / m.y), pos2(b.x / m.x, b.y / m.y))
    }
}

pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}

/// 유리를 그릴 때 함께 넘기는 것: 색, 배경, 유리 켬/끔
pub struct Look<'a> {
    pub pal: &'a Palette,
    pub backdrop: Option<&'a Backdrop>,
    pub glass: bool,
    pub screen: Rect,
    /// 창 유리: 창은 투명하고 카드만 그린다. 카드 안에는 흐린 바탕화면(`desk`)이 비친다
    pub see_through: bool,
    pub desk: Option<&'a Desk>,
}

impl Deref for Look<'_> {
    type Target = Palette;
    fn deref(&self) -> &Palette {
        self.pal
    }
}

/// 떠 있는 정도
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// 사이드바·탭 줄 (그림자 옅게)
    Panel,
    /// 팔레트·메뉴 (그림자 진하게, 더 불투명)
    Float,
}

impl Look<'_> {
    /// 유리 카드 한 장 (`docs/design.md` 10.3의 층을 아래에서 위로)
    pub fn card(&self, p: &Painter, r: Rect, radius: u8, depth: Depth) {
        let cr = CornerRadius::same(radius);
        let dark = self.pal.dark;
        let st = crate::tokens::style();
        let glass = self.glass && st.glass;
        // 꾸미기의 "불투명도": 자동 값 위에 더하기만 한다 (읽히는 최소값보다 투명해지지 않게)
        let boost = st.opacity as f32 / 100.0;
        // 6. 그림자 두 겹
        let far = if depth == Depth::Float { 0.32 } else { 0.22 };
        p.add(Shadow { offset: [0, 12], blur: 32, spread: 0, color: black(far) }.as_shape(r, cr));
        p.add(Shadow { offset: [0, 1], blur: 2, spread: 0, color: black(0.12) }.as_shape(r, cr));

        match (glass, self.backdrop) {
            // 창 유리: 흐린 바탕화면 위에 테마 색을 덮은 유리 카드 (떠 있는 창은 글이 잘 읽히게 더 진하게).
            // 바탕화면 그림이 없으면 반투명 카드
            (true, _) if self.see_through => {
                let (face, a) = if depth == Depth::Float { (self.pal.float, 0.88) } else { (self.pal.surface, 0.55) };
                match self.desk {
                    Some(d) => {
                        p.add(RectShape::filled(r, cr, Color32::WHITE).with_texture(d.tex.id(), d.uv(r)));
                        p.rect_filled(r, cr, with_alpha(face, (a + boost).min(0.96)));
                    }
                    None => {
                        p.rect_filled(r, cr, with_alpha(face, (a.max(0.82) + boost).min(0.96)));
                    }
                }
            }
            (true, Some(bd)) => {
                // 5. 뒤 배경 흐림 (미리 만든 텍스처)
                let uv = bd.uv(self.screen, r);
                p.add(RectShape::filled(r, cr, Color32::WHITE).with_texture(bd.blur.id(), uv));
                // 4. 면: 바탕색 × 자동 불투명도
                let mut a = bd.alpha_behind(self.screen, r);
                if depth == Depth::Float {
                    a += 0.18;
                }
                let a = (a + boost).min(0.96);
                let bg = self.pal.bg;
                p.rect_filled(r, cr, Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), (a * 255.0) as u8));
            }
            _ => {
                let face = if depth == Depth::Float { self.pal.float } else { self.pal.surface };
                p.rect_filled(r, cr, face);
            }
        }
        // 3. 테두리
        let edge = if dark { white(0.14) } else { white(0.65) };
        let edge = if glass { edge } else { self.pal.edge };
        p.rect_stroke(r, cr, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
        // 2. 가장자리 빛: 안쪽 위 1px
        if glass && st.edge_light {
            let hl = if dark { white(0.10) } else { white(0.75) };
            let inset = radius as f32;
            p.line_segment(
                [pos2(r.min.x + inset, r.min.y + 1.5), pos2(r.max.x - inset, r.min.y + 1.5)],
                Stroke::new(1.0_f32, hl),
            );
        }
    }

    /// 글자 대비 계산에 쓰이는 테마 모드
    pub fn mode(&self) -> Mode {
        if self.pal.dark { Mode::Dark } else { Mode::Light }
    }
}

fn black(a: f32) -> Color32 {
    Color32::from_black_alpha((a * 255.0) as u8)
}

fn white(a: f32) -> Color32 {
    Color32::from_white_alpha((a * 255.0) as u8)
}

/// 채도를 `k`배로 (흐린 유리 뒤가 탁해 보이지 않게)
fn saturate(rgba: &mut [u8], k: f32) {
    for px in rgba.as_chunks_mut::<4>().0.iter_mut() {
        let l = 0.2126 * px[0] as f32 + 0.7152 * px[1] as f32 + 0.0722 * px[2] as f32;
        for c in &mut px[..3] {
            *c = (l + (*c as f32 - l) * k).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// 밝기 격자 (가로 48칸)
fn luma_grid(img: &Image) -> LumaGrid {
    let gw = 48usize;
    let gh = ((gw as f32 * img.height as f32 / img.width.max(1) as f32).round() as usize).max(1);
    let mut rgba = Vec::with_capacity(gw * gh * 4);
    for y in 0..gh {
        for x in 0..gw {
            let sx = (x * img.width as usize / gw).min(img.width as usize - 1);
            let sy = (y * img.height as usize / gh).min(img.height as usize - 1);
            let o = (sy * img.width as usize + sx) * 4;
            rgba.extend_from_slice(&img.rgba[o..o + 4]);
        }
    }
    LumaGrid::new(&rgba, gw, gh, 1)
}

/// 배경 그림이 없을 때: 모서리 바깥을 단색으로
pub(crate) fn corner_mesh_solid(mesh: &mut Mesh, r: Rect, radius: f32, color: Color32) {
    let start = mesh.vertices.len();
    corner_mesh(mesh, r, radius, |_| egui::epaint::WHITE_UV);
    for v in &mut mesh.vertices[start..] {
        v.color = color;
    }
}

/// 네 모서리에서 둥근 선 바깥 조각을 삼각형으로 채운다.
fn corner_mesh(mesh: &mut Mesh, r: Rect, radius: f32, uv: impl Fn(egui::Pos2) -> egui::Pos2) {
    if radius <= 0.5 {
        return;
    }
    let steps = 8;
    // (모서리 점, 원 중심, 시작 각도)
    let corners = [
        (r.left_top(), pos2(r.min.x + radius, r.min.y + radius), 180.0_f32),
        (r.right_top(), pos2(r.max.x - radius, r.min.y + radius), 270.0),
        (r.right_bottom(), pos2(r.max.x - radius, r.max.y - radius), 0.0),
        (r.left_bottom(), pos2(r.min.x + radius, r.max.y - radius), 90.0),
    ];
    for (corner, center, start) in corners {
        let base = mesh.vertices.len() as u32;
        let v = |p: egui::Pos2| Vertex { pos: p, uv: uv(p), color: Color32::WHITE };
        mesh.vertices.push(v(corner));
        for i in 0..=steps {
            let a = (start + 90.0 * i as f32 / steps as f32).to_radians();
            mesh.vertices.push(v(pos2(center.x + radius * a.cos(), center.y + radius * a.sin())));
        }
        for i in 0..steps {
            mesh.add_triangle(base, base + 1 + i, base + 2 + i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_mesh_has_four_fans() {
        let mut m = Mesh::default();
        corner_mesh(&mut m, Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(100.0, 60.0)), 12.0, |p| p);
        assert_eq!(m.vertices.len(), 4 * 10);
        assert_eq!(m.indices.len(), 4 * 8 * 3);
        // 모든 점이 사각형 안에 있다
        assert!(
            m.vertices.iter().all(|v| v.pos.x >= -0.01 && v.pos.x <= 100.01 && v.pos.y >= -0.01 && v.pos.y <= 60.01)
        );
    }

    #[test]
    fn saturate_keeps_gray() {
        let mut px = [100, 100, 100, 255, 200, 100, 50, 255];
        saturate(&mut px, 1.5);
        assert_eq!(&px[..4], &[100, 100, 100, 255]);
        assert!(px[4] > 200 && px[6] < 50);
    }

    #[test]
    fn glass_is_thicker_over_bright_moon() {
        // 먹 테마: 달(오른쪽 위)은 밝아 카드가 더 진해야 한다
        let ctx = egui::Context::default();
        let img = wallpaper::render("ink", 320, 200);
        let theme = eve_theme::generate(&eve_theme::builtin("ink").unwrap());
        let bd = Backdrop::new(&ctx, &img, theme, 24.0);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1600.0, 1000.0));
        let moon = Rect::from_center_size(pos2(0.74 * 1600.0, 0.24 * 1000.0), egui::vec2(120.0, 120.0));
        let sky = Rect::from_min_size(pos2(40.0, 40.0), egui::vec2(160.0, 120.0));
        let (am, asky) = (bd.alpha_behind(screen, moon), bd.alpha_behind(screen, sky));
        assert!(am > asky, "달 {am} 하늘 {asky}");
        assert!((0.3..=0.96).contains(&asky));
    }
}
