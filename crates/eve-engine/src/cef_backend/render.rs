//! 화면 받기: GPU 공유 텍스처(`on_accelerated_paint`)를 wgpu 텍스처로 복사하거나, GPU가 없으면 CPU 그림(`on_paint`).
//!
//! GPU 경로는 CPU를 거치지 않는다 (설계 8·9: 4K60 영상에서 렉이 없게). 페이지마다 가장 최근 화면 한 장만 둔다.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use cef::*;

use super::Shared;
use crate::api::{self, PageEvent, PageId};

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
pub(crate) const MAX_IMPORT_FAILURES: u64 = 3;

/// BGRA(CEF) → RGBA
pub(crate) fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bgra.len());
    for px in bgra.chunks_exact(4) {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    out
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
            let frame = api::Frame::Cpu { rgba: bgra_to_rgba(bgra), width: width as u32, height: height as u32 };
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

pub(crate) fn handler(page: PageId, shared: Arc<Mutex<Shared>>) -> RenderHandler {
    PageRender::new(page, shared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgra_becomes_rgba() {
        assert_eq!(bgra_to_rgba(&[1, 2, 3, 4, 10, 20, 30, 40]), vec![3, 2, 1, 4, 30, 20, 10, 40]);
    }
}
