//! 탭: 깨어 있으면 웹뷰가 있고, 잠들면 주소·제목·썸네일·스크롤 위치만 남는다 (`docs/architecture.md` 3장).
//!
//! - 탭을 떠날 때 마지막 화면을 작은 JPEG(가로 480px)로 저장한다. 숨긴 웹뷰는 다시 그려지지 않으므로
//!   보이는 동안 찍어 둬야 한다
//! - 깨우면 썸네일을 먼저 보여 주고 그 뒤에서 다시 불러온 다음, 스크롤 위치를 되돌린다
//! - 소리를 재생 중이거나 입력을 고치는 중인 탭은 재우지 않는다 (주기적으로 페이지에 물어본다)

use eve_engine::servo_backend::servo::{RgbaImage, WebView};

pub type TabId = eve_lifecycle::TabId;

/// 썸네일 가로 크기
pub const THUMB_W: u32 = 480;

pub struct Tab {
    pub id: TabId,
    /// 없으면 잠든 탭
    pub wv: Option<WebView>,
    /// 잠든 탭의 주소·제목 (깨어 있는 동안에는 `refresh`로 웹뷰에서 옮겨 둔다)
    pub url: String,
    pub title: String,
    /// 마지막 화면 (JPEG)
    pub thumb: Option<Vec<u8>>,
    pub thumb_tex: Option<egui::TextureHandle>,
    pub scroll: (i32, i32),
    /// 깨우는 중: 다 불러올 때까지 썸네일을 덮어 보여 주고, 다 불러오면 스크롤을 되돌린다
    pub waking: bool,
    /// 마지막으로 물어본 보호 조건
    pub guard: Probe,
}

impl Tab {
    pub fn awake(id: TabId, wv: WebView) -> Self {
        let mut t = Tab::asleep(id, String::new(), String::new());
        t.wv = Some(wv);
        t.refresh();
        t
    }

    pub fn asleep(id: TabId, url: String, title: String) -> Self {
        Tab {
            id,
            wv: None,
            url,
            title,
            thumb: None,
            thumb_tex: None,
            scroll: (0, 0),
            waking: false,
            guard: Probe::default(),
        }
    }

    pub fn is_asleep(&self) -> bool {
        self.wv.is_none()
    }

    /// 깨어 있으면 웹뷰의 주소·제목을 옮겨 둔다
    pub fn refresh(&mut self) {
        if let Some(w) = self.wv.clone() {
            self.refresh_from(&w);
        }
    }

    pub fn refresh_from(&mut self, w: &WebView) {
        if let Some(u) = w.url() {
            self.url = u.to_string();
        }
        if let Some(t) = w.page_title() {
            self.title = t;
        }
    }

    pub fn url_or_blank(&self) -> String {
        if self.url.is_empty() { "about:blank".into() } else { self.url.clone() }
    }

    pub fn is_blank(&self) -> bool {
        self.url.is_empty() || self.url == "about:blank"
    }
}

/// 페이지에 물어본 결과
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub audio: bool,
    pub form: bool,
    pub scroll: (i32, i32),
}

/// 소리 재생 중인지, 입력을 고쳤는지, 스크롤 위치. 결과는 "1,0,0,1200" 같은 글자
pub const PROBE_JS: &str = "(function(){try{\
var a=[].slice.call(document.querySelectorAll('audio,video')).some(function(m){return !m.paused&&!m.muted&&m.currentTime>0});\
var f=[].slice.call(document.querySelectorAll('input,textarea')).some(function(e){\
return e.type!=='hidden'&&e.type!=='submit'&&e.type!=='button'&&e.type!=='checkbox'&&e.type!=='radio'&&e.value!==e.defaultValue});\
return [a?1:0,f?1:0,Math.round(window.scrollX),Math.round(window.scrollY)].join(',');\
}catch(e){return '0,0,0,0'}})()";

pub fn parse_probe(s: &str) -> Option<Probe> {
    let v: Vec<i64> = s.trim().trim_matches('"').split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    let [a, f, x, y] = v[..] else { return None };
    Some(Probe { audio: a == 1, form: f == 1, scroll: (x.clamp(0, 1 << 24) as i32, y.clamp(0, 1 << 24) as i32) })
}

/// 깨운 뒤 스크롤 되돌리기
pub fn scroll_js(scroll: (i32, i32)) -> String {
    format!("window.scrollTo({}, {})", scroll.0, scroll.1)
}

/// 화면을 가로 480px JPEG로. 빈 화면(한 가지 색)은 저장하지 않는다
pub fn encode_thumb(img: &RgbaImage) -> Option<Vec<u8>> {
    if img.width() == 0 || img.height() == 0 {
        return None;
    }
    let first = img.get_pixel(0, 0);
    let step = (img.width() * img.height() / 997).max(1);
    let uniform = img.pixels().step_by(step as usize).all(|p| p == first);
    if uniform {
        return None;
    }
    let small = image::imageops::thumbnail(img, THUMB_W.min(img.width()), {
        let h = (img.height() as u64 * THUMB_W.min(img.width()) as u64 / img.width() as u64) as u32;
        h.max(1)
    });
    let rgb = image::DynamicImage::ImageRgba8(small).to_rgb8();
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 72);
    enc.encode_image(&rgb).ok()?;
    Some(out)
}

pub fn decode_thumb(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_parsing() {
        assert_eq!(parse_probe("1,0,0,1200"), Some(Probe { audio: true, form: false, scroll: (0, 1200) }));
        assert_eq!(parse_probe("\"0,1,5,6\""), Some(Probe { audio: false, form: true, scroll: (5, 6) }));
        assert_eq!(parse_probe("0,0,-3,99999999999"), Some(Probe { audio: false, form: false, scroll: (0, 1 << 24) }));
        assert_eq!(parse_probe("oops"), None);
        assert_eq!(parse_probe("1,2,3"), None);
    }

    #[test]
    fn thumbnail_round_trip() {
        let mut img = RgbaImage::new(1280, 800);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]);
        }
        let jpg = encode_thumb(&img).expect("썸네일");
        assert!(jpg.len() < 120_000, "작아야 한다: {}", jpg.len());
        let back = decode_thumb(&jpg).expect("읽기");
        assert_eq!(back.size, [480, 300]);
    }

    #[test]
    fn blank_screens_are_not_saved() {
        let img = RgbaImage::from_pixel(640, 400, image::Rgba([255, 255, 255, 255]));
        assert!(encode_thumb(&img).is_none());
    }
}
