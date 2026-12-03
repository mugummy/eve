//! 엔진이 준 페이지 화면(`Frame`) → egui 텍스처.
//!
//! - GPU 화면(`Frame::Gpu`)은 복사하지 않고 그 wgpu 텍스처를 egui에 등록해 그린다 (설계 8·9)
//! - CPU 화면(GPU가 없을 때)은 BGRA 그대로 페이지별 wgpu 텍스처에 올려 같은 길로 그린다 (변환·egui 텍스처 관리 없이)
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

/// 페이지 한 장의 텍스처. 어느 쪽이든 렌더러에 wgpu 텍스처로 등록해 같은 길로 그린다
struct Slot {
    id: egui::TextureId,
    tex: wgpu::Texture,
    /// 앱이 만든 텍스처 (CPU 화면을 올리는 곳). 엔진의 텍스처(GPU 화면)에는 쓰지 않는다
    own: bool,
}

#[derive(Default)]
pub struct Compose {
    pages: HashMap<PageId, Slot>,
}

impl Compose {
    /// 엔진이 준 새 화면을 받는다.
    /// GPU 화면은 그 텍스처를 그대로 등록하고, CPU 화면(BGRA)은 바꾸지 않고 페이지의 `Bgra8Unorm` 텍스처에 올린다
    /// (크기가 같으면 그 텍스처를 다시 쓴다: 영상에서 매 화면 새로 만들지 않게)
    pub fn accept(
        &mut self,
        page: PageId,
        frame: Frame,
        renderer: &mut egui_wgpu::Renderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) {
        let (tex, own) = match frame {
            Frame::Gpu(tex) => (tex, false),
            Frame::Cpu { bgra, width, height } => {
                if width == 0 || height == 0 || bgra.len() != width as usize * height as usize * 4 {
                    return;
                }
                let reuse = self
                    .pages
                    .get(&page)
                    .filter(|s| s.own && s.tex.width() == width && s.tex.height() == height)
                    .map(|s| s.tex.clone());
                let fresh = reuse.is_none();
                let tex = reuse.unwrap_or_else(|| cpu_texture(device, width, height));
                queue.write_texture(
                    tex.as_image_copy(),
                    &bgra,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: Some(height),
                    },
                    tex.size(),
                );
                if !fresh {
                    return; // 등록된 텍스처 내용만 바뀌었다
                }
                (tex, true)
            }
        };
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        match self.pages.get_mut(&page) {
            Some(slot) => {
                renderer.update_egui_texture_from_wgpu_texture(device, &view, wgpu::FilterMode::Linear, slot.id);
                slot.tex = tex;
                slot.own = own;
            }
            None => {
                let id = renderer.register_native_texture(device, &view, wgpu::FilterMode::Linear);
                self.pages.insert(page, Slot { id, tex, own });
            }
        }
    }

    /// 그릴 텍스처와 그 픽셀 크기
    pub fn texture(&self, page: PageId) -> Option<(egui::TextureId, [u32; 2])> {
        let s = self.pages.get(&page)?;
        Some((s.id, [s.tex.width(), s.tex.height()]))
    }

    /// 페이지를 닫거나 재울 때. 렌더러에서 지워야 할 텍스처가 있으면 돌려준다 (`Renderer::free_texture`)
    pub fn forget(&mut self, page: PageId) -> Option<egui::TextureId> {
        self.pages.remove(&page).map(|s| s.id)
    }

    /// 마지막 화면 (썸네일용). GPU에서 읽으므로 장치가 있어야 한다
    pub fn snapshot(&self, page: PageId, gpu: Option<(&wgpu::Device, &wgpu::Queue)>) -> Option<image::RgbaImage> {
        let tex = &self.pages.get(&page)?.tex;
        let (device, queue) = gpu?;
        let (rgba, w, h) = eve_engine::cef_backend::read_rgba(device, queue, tex)?;
        image::RgbaImage::from_raw(w, h, rgba)
    }
}

/// CPU 화면을 올릴 텍스처 (그리기 + 썸네일 읽기)
fn cpu_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("eve-page-cpu"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// 소프트웨어 GPU라도 있으면 시험한다. 없으면 건너뛴다 (엔진의 gpu_tests와 같은 방법)
    fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
    }

    fn solid(w: u32, h: u32, bgra: [u8; 4]) -> Frame {
        Frame::Cpu { bgra: bgra.repeat((w * h) as usize), width: w, height: h }
    }

    #[test]
    fn cpu_frames_reuse_one_texture_and_keep_pixels() {
        let Some((device, queue)) = device() else {
            eprintln!("GPU 어댑터 없음: 건너뜀");
            return;
        };
        let mut r = egui_wgpu::Renderer::new(&device, wgpu::TextureFormat::Bgra8Unorm, Default::default());
        let mut c = Compose::default();
        c.accept(PageId(7), solid(4, 2, [10, 20, 30, 255]), &mut r, &device, &queue);
        let (first, size) = c.texture(PageId(7)).expect("텍스처");
        assert_eq!(size, [4, 2]);
        c.accept(PageId(7), solid(4, 2, [1, 2, 3, 255]), &mut r, &device, &queue);
        let (second, _) = c.texture(PageId(7)).unwrap();
        assert_eq!(first, second, "같은 크기면 같은 텍스처를 다시 쓴다");
        let shot = c.snapshot(PageId(7), Some((&device, &queue))).expect("썸네일 재료");
        assert_eq!(shot.get_pixel(0, 0).0, [3, 2, 1, 255], "BGRA로 올리고 RGBA로 읽는다");
        // 크기가 바뀌면 새 텍스처지만 egui ID는 그대로
        c.accept(PageId(7), solid(6, 3, [0, 0, 255, 255]), &mut r, &device, &queue);
        assert_eq!(c.texture(PageId(7)), Some((first, [6, 3])));
        assert_eq!(c.forget(PageId(7)), Some(first), "렌더러에서 지울 텍스처");
        assert!(c.texture(PageId(7)).is_none());
    }

    #[test]
    fn broken_cpu_frame_is_ignored() {
        let Some((device, queue)) = device() else { return };
        let mut r = egui_wgpu::Renderer::new(&device, wgpu::TextureFormat::Bgra8Unorm, Default::default());
        let mut c = Compose::default();
        c.accept(PageId(1), Frame::Cpu { bgra: vec![0; 7], width: 4, height: 2 }, &mut r, &device, &queue);
        assert!(c.texture(PageId(1)).is_none(), "크기와 길이가 안 맞는 화면은 버린다");
    }
}
