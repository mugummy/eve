//! 엔진이 준 페이지 화면(`Frame`) → egui 텍스처.
//!
//! - GPU 화면(`Frame::Gpu`)은 복사하지 않고 그 wgpu 텍스처를 egui에 등록해 그린다 (설계 8·9)
//! - CPU 화면(GPU가 없을 때)은 egui 텍스처로 올린다
//! - 탭을 재우기 전 마지막 화면을 썸네일로 읽는다 (`snapshot`)

use std::collections::HashMap;

use eve_engine::cef_backend::{FrameStats, MAX_IMPORT_FAILURES};
use eve_engine::{Frame, PageId, clamp_size};

/// GPU 공유 텍스처를 계속 가져오지 못한 페이지: 엔진이 새 페이지부터 CPU 화면으로 바꿨으므로(계획 1 Task 5),
/// 이미 열린 페이지는 다시 열어야 화면이 나온다 (그대로 두면 빈 화면)
pub fn pages_to_reopen(stats: &[(PageId, FrameStats)]) -> Vec<PageId> {
    stats.iter().filter(|(_, s)| s.import_failures >= MAX_IMPORT_FAILURES).map(|(p, _)| *p).collect()
}

/// 페이지에 줄 크기: 콘텐츠 영역의 CSS 픽셀 (egui 논리 좌표). 엔진은 여기에 배율을 곱해 그린다
pub fn page_size(rect: egui::Rect, _scale: f32) -> (u32, u32) {
    if !rect.is_positive() {
        return (1, 1);
    }
    clamp_size(rect.width().round() as u32, rect.height().round() as u32)
}

/// CPU 화면 → egui 그림
pub fn cpu_image(frame: &Frame) -> Option<egui::ColorImage> {
    match frame {
        Frame::Cpu { rgba, width, height } if rgba.len() == (*width as usize) * (*height as usize) * 4 => {
            Some(egui::ColorImage::from_rgba_unmultiplied([*width as usize, *height as usize], rgba))
        }
        _ => None,
    }
}

enum Slot {
    /// egui가 가진 텍스처 + 썸네일용 원본
    Cpu { tex: egui::TextureHandle, rgba: Vec<u8>, size: [u32; 2] },
    /// 렌더러에 등록한 엔진의 wgpu 텍스처 (복사 없음)
    Gpu { id: egui::TextureId, tex: wgpu::Texture },
}

#[derive(Default)]
pub struct Compose {
    pages: HashMap<PageId, Slot>,
}

impl Compose {
    /// 엔진이 준 새 화면을 받는다
    pub fn accept(
        &mut self,
        ctx: &egui::Context,
        page: PageId,
        frame: Frame,
        renderer: &mut egui_wgpu::Renderer,
        device: &wgpu::Device,
    ) {
        match frame {
            Frame::Gpu(tex) => self.accept_gpu(page, tex, renderer, device),
            cpu => {
                if let Some(Slot::Gpu { id, .. }) = self.pages.remove(&page) {
                    renderer.free_texture(&id);
                }
                self.accept_cpu(ctx, page, cpu);
            }
        }
    }

    pub fn accept_cpu(&mut self, ctx: &egui::Context, page: PageId, frame: Frame) {
        let Some(img) = cpu_image(&frame) else { return };
        let Frame::Cpu { rgba, width, height } = frame else { return };
        let size = [width, height];
        match self.pages.get_mut(&page) {
            Some(Slot::Cpu { tex, rgba: old, size: s }) => {
                tex.set(img, egui::TextureOptions::LINEAR);
                *old = rgba;
                *s = size;
            }
            _ => {
                let tex = ctx.load_texture(format!("eve-page-{}", page.0), img, egui::TextureOptions::LINEAR);
                self.pages.insert(page, Slot::Cpu { tex, rgba, size });
            }
        }
    }

    fn accept_gpu(
        &mut self,
        page: PageId,
        tex: wgpu::Texture,
        renderer: &mut egui_wgpu::Renderer,
        device: &wgpu::Device,
    ) {
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        match self.pages.get_mut(&page) {
            Some(Slot::Gpu { id, tex: old }) => {
                renderer.update_egui_texture_from_wgpu_texture(device, &view, wgpu::FilterMode::Linear, *id);
                *old = tex;
            }
            _ => {
                let id = renderer.register_native_texture(device, &view, wgpu::FilterMode::Linear);
                self.pages.insert(page, Slot::Gpu { id, tex });
            }
        }
    }

    /// 그릴 텍스처와 그 픽셀 크기
    pub fn texture(&self, page: PageId) -> Option<(egui::TextureId, [u32; 2])> {
        match self.pages.get(&page)? {
            Slot::Cpu { tex, size, .. } => Some((tex.id(), *size)),
            Slot::Gpu { id, tex } => Some((*id, [tex.width(), tex.height()])),
        }
    }

    /// 페이지를 닫거나 재울 때. 렌더러에서 지워야 할 텍스처가 있으면 돌려준다 (`Renderer::free_texture`)
    pub fn forget(&mut self, page: PageId) -> Option<egui::TextureId> {
        match self.pages.remove(&page)? {
            Slot::Gpu { id, .. } => Some(id),
            Slot::Cpu { .. } => None,
        }
    }

    /// 마지막 화면 (썸네일용). GPU 화면은 장치가 있어야 읽는다
    pub fn snapshot(&self, page: PageId, gpu: Option<(&wgpu::Device, &wgpu::Queue)>) -> Option<image::RgbaImage> {
        match self.pages.get(&page)? {
            Slot::Cpu { rgba, size, .. } => image::RgbaImage::from_raw(size[0], size[1], rgba.clone()),
            Slot::Gpu { tex, .. } => {
                let (device, queue) = gpu?;
                let (rgba, w, h) = eve_engine::cef_backend::read_rgba(device, queue, tex)?;
                image::RgbaImage::from_raw(w, h, rgba)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpu(w: u32, h: u32) -> Frame {
        let rgba = (0..w * h).flat_map(|i| [i as u8, 2, 3, 255]).collect();
        Frame::Cpu { rgba, width: w, height: h }
    }

    #[test]
    fn pages_whose_gpu_import_keeps_failing_are_reopened() {
        let ok = FrameStats { gpu_frames: 10, ..Default::default() };
        let failing = FrameStats { import_failures: 3, ..Default::default() };
        let once = FrameStats { import_failures: 1, ..Default::default() };
        let got = pages_to_reopen(&[(PageId(1), ok), (PageId(2), failing), (PageId(3), once)]);
        assert_eq!(got, [PageId(2)]);
    }

    #[test]
    fn page_size_is_css_pixels() {
        let rect = egui::Rect::from_min_size(egui::pos2(80.0, 8.0), egui::vec2(640.4, 399.6));
        assert_eq!(page_size(rect, 1.0), (640, 400));
        // 배율이 바뀌어도 CSS 크기는 같다 (엔진이 배율만큼 크게 그린다)
        assert_eq!(page_size(rect, 2.0), (640, 400));
        assert_eq!(page_size(egui::Rect::NOTHING, 1.0), (1, 1));
        assert_eq!(page_size(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::ZERO), 1.5), (1, 1));
    }

    #[test]
    fn cpu_frame_becomes_image_of_same_size() {
        let img = cpu_image(&cpu(4, 2)).unwrap();
        assert_eq!(img.size, [4, 2]);
        assert_eq!(img.pixels[1], egui::Color32::from_rgba_unmultiplied(1, 2, 3, 255));
    }

    #[test]
    fn cpu_texture_and_snapshot_then_forget() {
        let ctx = egui::Context::default();
        let mut c = Compose::default();
        c.accept_cpu(&ctx, PageId(7), cpu(4, 2));
        let (_, size) = c.texture(PageId(7)).expect("텍스처");
        assert_eq!(size, [4, 2]);
        let shot = c.snapshot(PageId(7), None).expect("썸네일 재료");
        assert_eq!((shot.width(), shot.height()), (4, 2));
        assert_eq!(shot.get_pixel(1, 0).0, [1, 2, 3, 255]);
        assert_eq!(c.forget(PageId(7)), None, "CPU 텍스처는 egui가 지운다 (렌더러에서 지울 것 없음)");
        assert!(c.texture(PageId(7)).is_none());
        assert!(c.snapshot(PageId(7), None).is_none());
    }
}
