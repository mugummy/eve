//! 화면 받기: GPU 공유 텍스처(`on_accelerated_paint`)를 wgpu 텍스처로 복사하거나, GPU가 없으면 CPU 그림(`on_paint`).
//!
//! GPU 경로는 CPU를 거치지 않는다 (설계 8·9: 4K60 영상에서 렉이 없게). 페이지마다 가장 최근 화면 한 장만 둔다.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use cef::*;

use super::Shared;
use crate::api::{self, PageEvent, PageId, bgra_to_rgba};

/// 페이지 하나의 화면 통계
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub gpu_frames: u64,
    pub cpu_frames: u64,
    /// GPU 공유 텍스처를 가져오지 못한 횟수
    pub import_failures: u64,
    /// 마지막 GPU 복사에 걸린 시간 (마이크로초)
    pub last_import_us: u64,
}

/// GPU 가져오기가 이만큼 연달아 실패하면 새 페이지부터 CPU 화면으로 바꾼다
pub const MAX_IMPORT_FAILURES: u64 = 3;

/// GPU 텍스처를 CPU로 읽는다 (썸네일용: 탭을 재우기 전 마지막 화면). RGBA, 한 줄 `width * 4` 바이트.
/// 8비트 RGBA·BGRA 텍스처만 (CEF 화면이 그렇다), 그 밖은 `None`
pub fn read_rgba(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Option<(Vec<u8>, u32, u32)> {
    use wgpu::TextureFormat as F;
    let bgra = match tex.format() {
        F::Bgra8Unorm | F::Bgra8UnormSrgb => true,
        F::Rgba8Unorm | F::Rgba8UnormSrgb => false,
        _ => return None,
    };
    let (w, h) = (tex.width(), tex.height());
    let row = w * 4;
    // 버퍼로 복사할 때 한 줄은 256바이트 배수여야 한다
    let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("eve-read-rgba"),
        size: padded as u64 * h as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("eve-read-rgba") });
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
    rx.recv().ok()?.ok()?;
    let data = slice.get_mapped_range().ok()?;
    let mut out = Vec::with_capacity((row * h) as usize);
    for y in 0..h as usize {
        let line = &data[y * padded as usize..][..row as usize];
        if bgra {
            out.extend_from_slice(&bgra_to_rgba(line));
        } else {
            out.extend_from_slice(line);
        }
    }
    Some((out, w, h))
}

fn ready(s: &mut Shared, page: PageId, frame: api::Frame) {
    s.frames.insert(page, frame);
    s.events.push((page, PageEvent::FrameReady));
}

wrap_render_handler! {
    pub(crate) struct PageRender {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            let Some(rect) = rect else { return };
            let ((w, h), _) = self.shared.lock().unwrap().sizes.get(&self.page).copied().unwrap_or(((800, 600), 1.0));
            rect.x = 0;
            rect.y = 0;
            rect.width = w as _;
            rect.height = h as _;
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, screen_info: Option<&mut ScreenInfo>) -> ::std::os::raw::c_int {
            let Some(info) = screen_info else { return 0 };
            let (_, scale) = self.shared.lock().unwrap().sizes.get(&self.page).copied().unwrap_or(((800, 600), 1.0));
            info.device_scale_factor = scale;
            1
        }

        fn start_dragging(
            &self,
            _browser: Option<&mut Browser>,
            drag_data: Option<&mut DragData>,
            allowed_ops: DragOperationsMask,
            x: ::std::os::raw::c_int,
            y: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            let Some(data) = drag_data else { return 0 };
            super::dnd::start(&self.shared, self.page, data, allowed_ops, (x as f32, y as f32));
            1
        }

        fn on_ime_composition_range_changed(
            &self,
            _browser: Option<&mut Browser>,
            _selected_range: Option<&cef::Range>,
            character_bounds: Option<&[Rect]>,
        ) {
            let b: Vec<(i32, i32, i32, i32)> =
                character_bounds.unwrap_or(&[]).iter().map(|r| (r.x, r.y, r.width, r.height)).collect();
            if let Some((x, y, w, h)) = ime_area(&b) {
                self.shared.lock().unwrap().events.push((self.page, PageEvent::ImeArea(x, y, w, h)));
            }
        }

        fn update_drag_cursor(&self, _browser: Option<&mut Browser>, operation: DragOperationsMask) {
            super::dnd::cursor(&self.shared, self.page, operation);
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: ::std::os::raw::c_int,
            height: ::std::os::raw::c_int,
        ) {
            if type_ != PaintElementType::VIEW || buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            let len = width as usize * height as usize * 4;
            // SAFETY: CEF가 이 콜백 동안 width*height*4 바이트 BGRA 버퍼를 준다
            let bgra = unsafe { std::slice::from_raw_parts(buffer, len) };
            // 바꾸지 않고 복사만 한다 (앱이 BGRA 텍스처에 그대로 올린다)
            let frame = api::Frame::Cpu { bgra: bgra.to_vec(), width: width as u32, height: height as u32 };
            let mut s = self.shared.lock().unwrap();
            s.stats.entry(self.page).or_default().cpu_frames += 1;
            ready(&mut s, self.page, frame);
        }

        fn on_accelerated_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            info: Option<&AcceleratedPaintInfo>,
        ) {
            use cef::osr_texture_import::shared_texture_handle::SharedTextureHandle;
            let Some(info) = info else { return };
            if type_ != PaintElementType::VIEW {
                return;
            }
            let gpu = self.shared.lock().unwrap().gpu.clone();
            let Some((device, queue)) = gpu else {
                self.failed();
                return;
            };
            let handle = SharedTextureHandle::new(info);
            if let SharedTextureHandle::Unsupported = handle {
                self.failed();
                return;
            }
            let t0 = Instant::now();
            // SAFETY: 이 콜백 안에서 부르고, device·queue는 같은 GPU의 것이다 (set_gpu)
            match unsafe { handle.import_texture(&device, &queue) } {
                Ok(tex) => {
                    let mut s = self.shared.lock().unwrap();
                    let st = s.stats.entry(self.page).or_default();
                    st.gpu_frames += 1;
                    st.last_import_us = t0.elapsed().as_micros() as u64;
                    ready(&mut s, self.page, api::Frame::Gpu(tex));
                }
                Err(_) => self.failed(),
            }
        }
    }
}

impl PageRender {
    fn failed(&self) {
        let mut s = self.shared.lock().unwrap();
        let st = s.stats.entry(self.page).or_default();
        st.import_failures += 1;
        if st.import_failures >= MAX_IMPORT_FAILURES {
            s.force_software = true;
        }
    }
}

/// 조합 중인 글자들을 감싸는 자리 (없으면 `None`). 크기가 0인 글자 자리(커서)도 받는다
pub(crate) fn ime_area(bounds: &[(i32, i32, i32, i32)]) -> Option<(f32, f32, f32, f32)> {
    let first = bounds.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.0, first.1, first.0 + first.2, first.1 + first.3);
    for &(x, y, w, h) in &bounds[1..] {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x + w);
        y1 = y1.max(y + h);
    }
    Some((x0 as f32, y0 as f32, (x1 - x0).max(1) as f32, (y1 - y0).max(1) as f32))
}

pub(crate) fn handler(page: PageId, shared: Arc<Mutex<Shared>>) -> RenderHandler {
    PageRender::new(page, shared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_area_wraps_all_composing_characters() {
        assert_eq!(ime_area(&[]), None);
        assert_eq!(ime_area(&[(10, 20, 14, 18)]), Some((10.0, 20.0, 14.0, 18.0)));
        assert_eq!(ime_area(&[(10, 20, 14, 18), (24, 20, 14, 18)]), Some((10.0, 20.0, 28.0, 18.0)));
        assert_eq!(ime_area(&[(5, 5, 0, 0)]), Some((5.0, 5.0, 1.0, 1.0)), "커서 자리");
    }

    #[test]
    fn bgra_becomes_rgba() {
        assert_eq!(bgra_to_rgba(&[1, 2, 3, 4, 10, 20, 30, 40]), vec![3, 2, 1, 4, 30, 20, 10, 40]);
    }
}

#[cfg(test)]
mod gpu_tests {
    use super::*;

    /// 소프트웨어 GPU(GL·Vulkan)라도 있으면 시험한다. 없으면 건너뛴다 (CEF 화면은 진짜 GPU에서만 GPU 경로로 온다)
    fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
    }

    #[test]
    fn read_rgba_round_trips_bgra_and_rgba() {
        let Some((device, queue)) = device() else {
            eprintln!("GPU 어댑터 없음: 건너뜀");
            return;
        };
        // 폭 70: 한 줄 280바이트 → 256바이트 정렬 때문에 줄 사이에 빈칸이 생기는 경우까지
        let (w, h) = (70u32, 3u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 256) as u8, (i * 7 % 256) as u8, 200, 255]).collect();
        for format in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Bgra8Unorm] {
            let upload = if format == wgpu::TextureFormat::Bgra8Unorm { bgra_to_rgba(&rgba) } else { rgba.clone() };
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                tex.as_image_copy(),
                &upload,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                tex.size(),
            );
            let (out, ow, oh) = read_rgba(&device, &queue, &tex).expect("읽기");
            assert_eq!((ow, oh), (w, h));
            assert_eq!(out, rgba, "{format:?}");
        }
    }
}
