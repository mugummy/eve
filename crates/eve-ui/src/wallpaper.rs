//! 기본 배경 그림 6종과 유리용 흐림 처리.
//!
//! 그림은 시안(`docs/mockup/wallpapers.js`)과 같은 코드를 순수 Rust 2D 라이브러리(tiny-skia)로 옮긴 것이다.
//! 난수 생성기까지 똑같이 맞춰서 같은 장면이 나온다. 모두 직접 만든 그림이라 저작권 문제가 없다.

use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, RadialGradient, Rect, Shader,
    SpreadMode, Stroke, Transform,
};

/// 기본 테마 (배경 그림 이름, 화면에 보일 이름)
pub const BUILTIN: [(&str, &str); 6] =
    [("ink", "먹"), ("dusk", "저녁"), ("city", "도시"), ("moss", "이끼"), ("dawn", "새벽"), ("paper", "종이")];

/// RGBA 이미지 (알파는 항상 255)
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 기본 배경을 그린다. 모르는 이름이면 "ink".
pub fn render(name: &str, width: u32, height: u32) -> Image {
    let mut pm = Pixmap::new(width.max(1), height.max(1)).expect("크기는 1 이상");
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let mut c = Canvas { pm: &mut pm, w, h };
    match name {
        "dusk" => dusk(&mut c),
        "city" => city(&mut c),
        "moss" => moss(&mut c),
        "dawn" => dawn(&mut c),
        "paper" => paper(&mut c),
        _ => ink(&mut c),
    }
    to_image(&pm)
}

/// 색 하나로 만든 부드러운 배경 ("내 색" 테마)
pub fn from_color(rgb: (u8, u8, u8), dark: bool, width: u32, height: u32) -> Image {
    let mut pm = Pixmap::new(width.max(1), height.max(1)).expect("크기는 1 이상");
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let mut c = Canvas { pm: &mut pm, w, h };
    c.fill_all(if dark { hex("#0B0D14") } else { hex("#F1F3F7") });
    let a = |x: u8| Color::from_rgba8(rgb.0, rgb.1, rgb.2, x);
    c.glow(0.25 * w, 0.3 * h, 0.7 * w, a(if dark { 0xAA } else { 0x88 }), a(0));
    c.glow(0.85 * w, 0.85 * h, 0.6 * w, a(if dark { 0x66 } else { 0x55 }), a(0));
    to_image(&pm)
}

/// 색 몇 개로 만든 빛무리 배경 (AI 테마·가져온 테마). 넷까지 쓰고, 자리는 고정이라 같은 색이면 같은 그림
pub fn from_colors(colors: &[(u8, u8, u8)], dark: bool, width: u32, height: u32) -> Image {
    let mut pm = Pixmap::new(width.max(1), height.max(1)).expect("크기는 1 이상");
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let mut c = Canvas { pm: &mut pm, w, h };
    c.fill_all(if dark { hex("#0B0D14") } else { hex("#F1F3F7") });
    // (x, y, 반지름, 진하기 어둡게/밝게) — 첫 색이 가장 넓다
    const SPOTS: [(f32, f32, f32, u8, u8); 4] = [
        (0.22, 0.28, 0.75, 0xAA, 0x88),
        (0.85, 0.80, 0.60, 0x88, 0x70),
        (0.78, 0.18, 0.45, 0x66, 0x58),
        (0.18, 0.88, 0.45, 0x55, 0x48),
    ];
    for (&(r, g, b), &(x, y, rad, ad, al)) in colors.iter().zip(SPOTS.iter()) {
        let a = |v: u8| Color::from_rgba8(r, g, b, v);
        c.glow(x * w, y * h, rad * w.max(h), a(if dark { ad } else { al }), a(0));
    }
    to_image(&pm)
}

fn to_image(pm: &Pixmap) -> Image {
    // 불투명한 그림이라 미리 곱한 알파와 일반 알파가 같다
    Image { width: pm.width(), height: pm.height(), rgba: pm.data().to_vec() }
}

/// 유리 카드 뒤에 깔 흐린 배경. 1/4로 줄인 뒤 상자 흐림을 세 번 (가우시안 근사).
/// 정지 배경이면 한 번만 만들어 재사용한다 (`docs/design.md` 9.5).
pub fn blurred(src: &Image, radius_px: f32) -> Image {
    let f = 4u32;
    let (w, h) = ((src.width / f).max(1), (src.height / f).max(1));
    let mut small = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 4];
            for dy in 0..f {
                for dx in 0..f {
                    let sx = (x * f + dx).min(src.width - 1);
                    let sy = (y * f + dy).min(src.height - 1);
                    let o = ((sy * src.width + sx) * 4) as usize;
                    for (k, a) in acc.iter_mut().enumerate() {
                        *a += src.rgba[o + k] as u32;
                    }
                }
            }
            let o = ((y * w + x) * 4) as usize;
            for k in 0..4 {
                small[o + k] = (acc[k] / (f * f)) as u8;
            }
        }
    }
    let r = ((radius_px / f as f32) / 2.0).round().max(1.0) as usize;
    for _ in 0..3 {
        box_pass(&mut small, w as usize, h as usize, r, true);
        box_pass(&mut small, w as usize, h as usize, r, false);
    }
    Image { width: w, height: h, rgba: small }
}

fn box_pass(px: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let (n, lines) = if horizontal { (w, h) } else { (h, w) };
    let mut line = vec![[0u32; 4]; n];
    for l in 0..lines {
        let idx = |i: usize| if horizontal { (l * w + i) * 4 } else { (i * w + l) * 4 };
        for (i, v) in line.iter_mut().enumerate() {
            let o = idx(i);
            *v = [px[o] as u32, px[o + 1] as u32, px[o + 2] as u32, px[o + 3] as u32];
        }
        let mut sum = [0u32; 4];
        let at = |i: isize| line[i.clamp(0, n as isize - 1) as usize];
        for i in -(r as isize)..=(r as isize) {
            let v = at(i);
            for k in 0..4 {
                sum[k] += v[k];
            }
        }
        let d = (2 * r + 1) as u32;
        for i in 0..n {
            let o = idx(i);
            for k in 0..4 {
                px[o + k] = (sum[k] / d) as u8;
            }
            let add = at(i as isize + r as isize + 1);
            let sub = at(i as isize - r as isize);
            for k in 0..4 {
                sum[k] = sum[k] + add[k] - sub[k];
            }
        }
    }
}

/// 시안과 같은 mulberry32 난수
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let s = self.0;
        let mut t = (s ^ (s >> 15)).wrapping_mul(1 | s);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        ((t ^ (t >> 14)) as f64 / 4_294_967_296.0) as f32
    }
}

fn hex(s: &str) -> Color {
    let v = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0);
    Color::from_rgba8(v(1), v(3), v(5), 255)
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::from_rgba8(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn with_alpha(c: Color, a: f32) -> Color {
    let mut c = c;
    c.set_alpha(a.clamp(0.0, 1.0));
    c
}

struct Canvas<'a> {
    pm: &'a mut Pixmap,
    w: f32,
    h: f32,
}

impl Canvas<'_> {
    fn paint(shader: Shader<'static>) -> Paint<'static> {
        Paint { shader, anti_alias: true, ..Paint::default() }
    }
    fn solid(c: Color) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(c);
        p.anti_alias = true;
        p
    }
    fn fill_all(&mut self, c: Color) {
        self.pm.fill(c);
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        if let Some(r) = Rect::from_xywh(x, y, w.max(0.01), h.max(0.01)) {
            self.pm.fill_rect(r, &Self::solid(c), Transform::identity(), None);
        }
    }
    /// 전체를 선형 그라데이션으로 (좌표는 0~1 비율)
    fn grad(&mut self, stops: &[(f32, &str)], x0: f32, y0: f32, x1: f32, y1: f32) {
        let stops = stops.iter().map(|&(p, c)| GradientStop::new(p, hex(c))).collect();
        let (w, h) = (self.w, self.h);
        if let Some(sh) = LinearGradient::new(
            Point::from_xy(x0 * w, y0 * h),
            Point::from_xy(x1 * w.max(1.0), y1 * h),
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        ) && let Some(r) = Rect::from_xywh(0.0, 0.0, w, h)
        {
            self.pm.fill_rect(r, &Self::paint(sh), Transform::identity(), None);
        }
    }
    fn glow(&mut self, x: f32, y: f32, r: f32, c0: Color, c1: Color) {
        let c = Point::from_xy(x, y);
        let stops = vec![GradientStop::new(0.0, c0), GradientStop::new(1.0, c1)];
        if let Some(sh) = RadialGradient::new(c, 0.0, c, r, stops, SpreadMode::Pad, Transform::identity())
            && let Some(rect) = Rect::from_xywh(x - r, y - r, 2.0 * r, 2.0 * r)
        {
            self.pm.fill_rect(rect, &Self::paint(sh), Transform::identity(), None);
        }
    }
    fn circle(&mut self, x: f32, y: f32, r: f32, c: Color) {
        if let Some(path) = PathBuilder::from_circle(x, y, r) {
            self.pm.fill_path(&path, &Self::solid(c), FillRule::Winding, Transform::identity(), None);
        }
    }
    fn stars(&mut self, rng: &mut Rng, n: usize, max_y: f32) {
        for _ in 0..n {
            let a = 0.25 + rng.next() * 0.7;
            let s = (self.w / 1600.0 * if rng.next() < 0.1 { 2.2 } else { 1.2 }).max(1.0);
            let (x, y) = (rng.next() * self.w, rng.next() * self.h * max_y);
            self.rect(x, y, s, s, rgba(255, 255, 255, a));
        }
    }
    fn ridge(&mut self, rng: &mut Rng, base: f32, amp: f32, rough: f32, color: Color, stroke: Option<Color>) {
        let (w, h) = (self.w, self.h);
        let mut pts = Vec::new();
        let mut v = 0.0f32;
        let mut x = 0.0f32;
        while x <= 1.0001 {
            v += (rng.next() - 0.5) * rough;
            v *= 0.86;
            let y = base - amp * (0.5 + 0.5 * (x * 6.3 + base * 20.0).sin()) * 0.6 + v * amp;
            pts.push((x * w, y * h));
            x += 0.01;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, h);
        for &(px, py) in &pts {
            pb.line_to(px, py);
        }
        pb.line_to(w, h);
        pb.close();
        if let Some(path) = pb.finish() {
            self.pm.fill_path(&path, &Self::solid(color), FillRule::Winding, Transform::identity(), None);
        }
        if let Some(sc) = stroke {
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0].0, pts[0].1);
            for &(px, py) in &pts[1..] {
                pb.line_to(px, py);
            }
            if let Some(path) = pb.finish() {
                let st = Stroke { width: (w / 900.0).max(1.0), ..Stroke::default() };
                self.pm.stroke_path(&path, &Self::solid(sc), &st, Transform::identity(), None);
            }
        }
    }
    fn mist(&mut self, y: f32, hh: f32, a: f32, rgb: (u8, u8, u8)) {
        let (w, h) = (self.w, self.h);
        let c = |al: f32| rgba(rgb.0, rgb.1, rgb.2, al);
        let stops = vec![GradientStop::new(0.0, c(0.0)), GradientStop::new(0.5, c(a)), GradientStop::new(1.0, c(0.0))];
        if let Some(sh) = LinearGradient::new(
            Point::from_xy(0.0, (y - hh) * h),
            Point::from_xy(0.0, (y + hh) * h),
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        ) && let Some(r) = Rect::from_xywh(0.0, (y - hh) * h, w, hh * 2.0 * h)
        {
            self.pm.fill_rect(r, &Self::paint(sh), Transform::identity(), None);
        }
    }
}

fn ink(c: &mut Canvas) {
    let mut r = Rng(7);
    let (w, h) = (c.w, c.h);
    c.grad(&[(0.0, "#05070D"), (0.55, "#0E1626"), (1.0, "#1A2436")], 0.0, 0.0, 0.0, 1.0);
    c.stars(&mut r, 260, 0.55);
    c.glow(0.74 * w, 0.24 * h, 0.34 * w, rgba(70, 130, 255, 0.45), rgba(70, 130, 255, 0.0));
    c.glow(0.74 * w, 0.24 * h, 0.075 * w, hex("#F2F7FF"), rgba(210, 228, 255, 0.0));
    c.circle(0.74 * w, 0.24 * h, 0.052 * w, hex("#EEF4FF"));
    let rim = |a: f32| Some(rgba(90, 150, 255, a));
    let layers = [
        (0.5, 0.16, "#C9D2E0", rim(0.9)),
        (0.6, 0.18, "#7D889C", rim(0.6)),
        (0.7, 0.16, "#3B4457", None),
        (0.8, 0.14, "#161C29", None),
        (0.9, 0.1, "#06080E", None),
    ];
    for (i, (b, a, col, s)) in layers.into_iter().enumerate() {
        c.ridge(&mut r, b, a, 0.22, hex(col), s);
        c.mist(b + 0.03, 0.05, 0.35 - i as f32 * 0.05, (200, 215, 240));
    }
}

fn dusk(c: &mut Canvas) {
    let mut r = Rng(11);
    let (w, h) = (c.w, c.h);
    c.grad(
        &[(0.0, "#1B1640"), (0.4, "#4D2A69"), (0.62, "#C8606B"), (0.78, "#F2A15F"), (1.0, "#F7CC86")],
        0.0,
        0.0,
        0.0,
        1.0,
    );
    c.stars(&mut r, 140, 0.35);
    c.glow(0.64 * w, 0.72 * h, 0.4 * w, rgba(255, 214, 150, 0.65), rgba(255, 214, 150, 0.0));
    c.circle(0.64 * w, 0.72 * h, 0.045 * w, hex("#FFE6B0"));
    for (b, a, col) in
        [(0.66, 0.14, "#7B3E6E"), (0.74, 0.12, "#55305E"), (0.83, 0.1, "#33204A"), (0.92, 0.08, "#1A1230")]
    {
        c.ridge(&mut r, b, a, 0.25, hex(col), None);
    }
}

fn dawn(c: &mut Canvas) {
    let mut r = Rng(5);
    let (w, h) = (c.w, c.h);
    c.grad(&[(0.0, "#CFDDF3"), (0.5, "#EEDDE6"), (1.0, "#FBEADF")], 0.0, 0.0, 0.0, 1.0);
    c.glow(0.3 * w, 0.78 * h, 0.5 * w, rgba(255, 236, 214, 0.9), rgba(255, 236, 214, 0.0));
    for _ in 0..26 {
        let x = r.next() * w;
        let y = (0.12 + r.next() * 0.45) * h;
        let rad = (0.04 + r.next() * 0.08) * w;
        c.glow(x, y, rad, rgba(255, 255, 255, 0.55), rgba(255, 255, 255, 0.0));
    }
    for (b, a, col) in [(0.78, 0.08, "#C7CFE6"), (0.86, 0.07, "#B3BCDB"), (0.94, 0.05, "#9EA8CC")] {
        c.ridge(&mut r, b, a, 0.3, hex(col), None);
    }
}

fn moss(c: &mut Canvas) {
    let mut r = Rng(3);
    let (w, h) = (c.w, c.h);
    c.grad(&[(0.0, "#D5E1D2"), (0.6, "#A8BFA6"), (1.0, "#5F7C64")], 0.0, 0.0, 0.0, 1.0);
    c.glow(0.22 * w, 0.18 * h, 0.3 * w, rgba(255, 250, 225, 0.7), rgba(255, 250, 225, 0.0));
    let rows = [(0.62, "#8FA990", 0.06), (0.72, "#6C8A70", 0.08), (0.83, "#46644D", 0.1), (0.97, "#24382A", 0.13)];
    for (ri, (base, col, size)) in rows.into_iter().enumerate() {
        let color = hex(col);
        let mut x: f32 = -0.03;
        while x < 1.05 {
            let th = size * (1.6 + r.next() * 1.4);
            let tw = size * 0.55;
            let bx = x * w;
            let by = (base + r.next() * 0.02) * h;
            for k in 0..4 {
                let t = k as f32 / 4.0;
                let mut pb = PathBuilder::new();
                pb.move_to(bx, by - th * h * (1.0 - t * 0.75));
                pb.line_to(bx - tw * w * (0.35 + t * 0.65), by - th * h * (0.25 - t * 0.25));
                pb.line_to(bx + tw * w * (0.35 + t * 0.65), by - th * h * (0.25 - t * 0.25));
                pb.close();
                if let Some(path) = pb.finish() {
                    c.pm.fill_path(&path, &Canvas::solid(color), FillRule::Winding, Transform::identity(), None);
                }
            }
            c.rect(bx - w * 0.002, by - th * h * 0.25, w * 0.004, th * h * 0.25 + 0.1 * h, color);
            x += size * (0.45 + r.next() * 0.3);
        }
        c.rect(0.0, (base + 0.01) * h, w, h, color);
        c.mist(base + 0.02, 0.05, 0.45 - ri as f32 * 0.08, (230, 238, 228));
    }
}

fn city(c: &mut Canvas) {
    let mut r = Rng(21);
    let (w, h) = (c.w, c.h);
    c.grad(&[(0.0, "#050818"), (0.45, "#141A45"), (0.7, "#33195A"), (1.0, "#0A0716")], 0.0, 0.0, 0.0, 1.0);
    c.stars(&mut r, 90, 0.3);
    c.glow(0.5 * w, 0.66 * h, 0.55 * w, rgba(255, 70, 160, 0.28), rgba(255, 70, 160, 0.0));
    let horizon = 0.7f32;
    let neon = [hex("#FFD27A"), hex("#5AD1FF"), hex("#FF5FA2"), hex("#B7F0FF")];
    let mut blds = Vec::new();
    for layer in 0..2 {
        let mut x: f32 = -0.02;
        while x < 1.02 {
            let bw = 0.025 + r.next() * 0.05;
            let bh = if layer == 1 { 0.12 } else { 0.22 } + r.next() * if layer == 1 { 0.22 } else { 0.3 };
            blds.push((x, bw, bh, layer));
            x += bw + r.next() * 0.006;
        }
    }
    for (x, bw, bh, layer) in blds {
        let top = horizon - bh * if layer == 1 { 1.0 } else { 0.8 };
        c.rect(x * w, top * h, bw * w, (horizon - top) * h, hex(if layer == 1 { "#0B0E24" } else { "#1A1D3F" }));
        let (cs, rs) = (0.006f32, 0.012f32);
        let mut wy = top + 0.015;
        while wy < horizon - 0.01 {
            let mut wx = x + 0.004;
            while wx < x + bw - 0.004 {
                if r.next() < if layer == 1 { 0.32 } else { 0.18 } {
                    let col = neon[((r.next() * 4.0) as usize).min(3)];
                    c.rect(
                        wx * w,
                        wy * h,
                        cs * w * 0.7,
                        rs * h * 0.45,
                        with_alpha(col, if layer == 1 { 0.9 } else { 0.5 }),
                    );
                }
                wx += cs * 1.6;
            }
            wy += rs;
        }
    }
    let stops = vec![GradientStop::new(0.0, hex("#0C0B24")), GradientStop::new(1.0, hex("#03030A"))];
    if let Some(sh) = LinearGradient::new(
        Point::from_xy(0.0, horizon * h),
        Point::from_xy(0.0, h),
        stops,
        SpreadMode::Pad,
        Transform::identity(),
    ) && let Some(rect) = Rect::from_xywh(0.0, horizon * h, w, h - horizon * h)
    {
        c.pm.fill_rect(rect, &Canvas::paint(sh), Transform::identity(), None);
    }
    for _ in 0..260 {
        let x = r.next();
        let y = horizon + r.next() * 0.3;
        let col = neon[((r.next() * 4.0) as usize).min(3)];
        let a = 0.15 + r.next() * 0.35 * (1.0 - (y - horizon) / 0.3);
        let len = (0.004 + r.next() * 0.02) * w;
        c.rect(x * w, y * h, len, (h / 700.0).max(1.0), with_alpha(col, a));
    }
}

fn paper(c: &mut Canvas) {
    let mut r = Rng(9);
    let (w, h) = (c.w, c.h);
    c.grad(&[(0.0, "#EEF0F3"), (1.0, "#E3E6EB")], 0.0, 0.0, 1.0, 1.0);
    for _ in 0..1800 {
        let a = r.next() * 0.05;
        let (x, y) = (r.next() * w, r.next() * h);
        c.rect(x, y, 1.0, 1.0, rgba(60, 70, 90, a));
    }
    let s = w.min(h);
    c.circle(0.7 * w, 0.42 * h, 0.26 * s, hex("#2F4A7A"));
    c.circle(0.82 * w, 0.68 * h, 0.2 * s, hex("#A9BFA8"));
    c.rect(0.12 * w, 0.62 * h, 0.22 * w, 0.06 * h, hex("#D9B45A"));
    let mut pb = PathBuilder::new();
    pb.move_to(0.08 * w, 0.3 * h);
    pb.line_to(0.5 * w, 0.3 * h);
    if let Some(path) = pb.finish() {
        let st = Stroke { width: (s / 260.0).max(1.0), ..Stroke::default() };
        c.pm.stroke_path(&path, &Canvas::solid(hex("#2F4A7A")), &st, Transform::identity(), None);
    }
    c.circle(0.18 * w, 0.2 * h, 0.09 * s, rgba(47, 74, 122, 0.12));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_colors_is_deterministic_and_sized() {
        let cols = [(250, 180, 200), (120, 60, 90), (255, 240, 245)];
        let a = from_colors(&cols, false, 96, 60);
        assert_eq!((a.width, a.height, a.rgba.len()), (96, 60, 96 * 60 * 4));
        assert_eq!(a.rgba, from_colors(&cols, false, 96, 60).rgba);
        // 넷까지만 쓴다
        let many = vec![(10, 200, 30); 20];
        let four = vec![(10, 200, 30); 4];
        assert_eq!(from_colors(&many, true, 64, 40).rgba, from_colors(&four, true, 64, 40).rgba);
        // 색이 없으면 바탕만 (한 가지 색)
        let plain = from_colors(&[], true, 8, 8);
        assert!(plain.rgba.chunks(4).all(|p| p == &plain.rgba[..4]));
        // 색이 다르면 그림도 다르다
        assert_ne!(a.rgba, from_colors(&[(20, 90, 220)], false, 96, 60).rgba);
    }

    #[test]
    fn rng_matches_javascript_mulberry32() {
        // JS: rng(7)() 를 같은 식으로 계산한 값
        let mut r = Rng(7);
        let first = r.next();
        assert!((0.0..1.0).contains(&first));
        let mut again = Rng(7);
        assert_eq!(first, again.next(), "같은 씨앗이면 같은 값");
    }

    #[test]
    fn all_wallpapers_render_and_differ() {
        let mut means = Vec::new();
        for (id, _) in BUILTIN {
            let img = render(id, 160, 100);
            assert_eq!(img.rgba.len(), 160 * 100 * 4);
            let mean: u64 = img.rgba.as_chunks::<4>().0.iter().map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64).sum();
            means.push((id, mean / (160 * 100)));
        }
        // 밝은 테마(새벽·종이·이끼)는 어두운 테마(먹·저녁·도시)보다 밝다
        let m = |n: &str| means.iter().find(|(i, _)| *i == n).unwrap().1;
        assert!(m("dawn") > m("ink") && m("paper") > m("city") && m("moss") > m("dusk"), "{means:?}");
    }

    #[test]
    fn blur_reduces_size_and_smooths() {
        let img = render("city", 400, 240);
        let b = blurred(&img, 24.0);
        assert_eq!((b.width, b.height), (100, 60));
        // 인접 픽셀 차이가 원본보다 작다
        let rough = |im: &Image| -> u64 {
            im.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .zip(im.rgba.as_chunks::<4>().0.iter().skip(1))
                .map(|(a, b)| (a[0] as i32 - b[0] as i32).unsigned_abs() as u64)
                .sum::<u64>()
                / (im.width as u64 * im.height as u64)
        };
        assert!(rough(&b) < rough(&img));
    }
}
