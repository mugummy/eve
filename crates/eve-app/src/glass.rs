//! 창 유리: 창은 투명하게 두고 사이드바·탭 줄·페이지 같은 카드만 그린다. 카드 사이로는 실제 바탕화면이 보인다.
//!
//! 유리 카드 안에는 바탕화면 그림을 흐리게 깐다 (창이 바탕화면의 어디에 있는지 맞춰서) — Windows 11의 Mica와
//! 같은 방식이다. OS의 흐림 효과(Acrylic·vibrancy)는 창 전체를 흐리게 덮어 카드 사이까지 뿌연 사각형이 생기므로 쓰지 않는다.
//!
//! - Windows·macOS: 기본으로 켠다
//! - 리눅스: 합성기가 있어야 투명이 되므로 `EVE_GLASS=1`일 때만 (시험용). `EVE_DESKTOP=그림`으로 바탕화면 그림을 정할 수 있다

use std::path::PathBuf;

/// 이 OS에서 창 유리를 쓸 수 있는가 (창을 만들기 전에 투명 창으로 만들지 정한다)
pub fn available() -> bool {
    cfg!(any(target_os = "windows", target_os = "macos")) || std::env::var_os("EVE_GLASS").is_some()
}

/// 바탕화면 그림 파일 경로 (메인 스레드에서 부른다: macOS는 그래야 화면 정보를 얻을 수 있다)
pub fn desktop_wallpaper() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("EVE_DESKTOP") {
        return Some(PathBuf::from(p));
    }
    os_wallpaper()
}

#[cfg(target_os = "windows")]
fn os_wallpaper() -> Option<PathBuf> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETDESKWALLPAPER, SystemParametersInfoW};
    let mut buf = [0u16; 1024];
    let ok = unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, buf.as_mut_ptr().cast(), 0) };
    if ok == 0 {
        return None;
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..n]);
    (!s.is_empty()).then(|| PathBuf::from(s))
}

#[cfg(target_os = "macos")]
fn os_wallpaper() -> Option<PathBuf> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSScreen, NSWorkspace};
    let mtm = MainThreadMarker::new()?;
    let screen = NSScreen::mainScreen(mtm)?;
    let url = NSWorkspace::sharedWorkspace().desktopImageURLForScreen(&screen)?;
    let path = url.path()?;
    Some(PathBuf::from(path.to_string()))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn os_wallpaper() -> Option<PathBuf> {
    for key in ["picture-uri-dark", "picture-uri"] {
        let out =
            std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.background", key]).output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_string();
        if let Some(p) = s.strip_prefix("file://") {
            return Some(PathBuf::from(p));
        }
    }
    None
}

/// 그림을 읽어 화면 비율에 맞게 잘라(채우기) 폭 1280으로 줄인다. 뒤 스레드에서 부른다
pub fn load_desktop(path: &std::path::Path, screen_w: u32, screen_h: u32) -> Option<eve_ui::wallpaper::Image> {
    // Windows의 TranscodedWallpaper처럼 확장자가 없는 파일도 있어 내용으로 형식을 알아낸다
    let img = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?.to_rgb8();
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let target = screen_w.max(1) as f32 / screen_h.max(1) as f32;
    let (cw, ch) = if iw / ih > target { (ih * target, ih) } else { (iw, iw / target) };
    let (cx, cy) = ((iw - cw) / 2.0, (ih - ch) / 2.0);
    let crop = image::imageops::crop_imm(&img, cx as u32, cy as u32, cw as u32, ch as u32).to_image();
    let out_w = 1280u32;
    let out_h = ((out_w as f32) / target).round().max(1.0) as u32;
    let small = image::imageops::resize(&crop, out_w, out_h, image::imageops::FilterType::Triangle);
    let mut rgba = Vec::with_capacity((out_w * out_h * 4) as usize);
    for px in small.pixels() {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    Some(eve_ui::wallpaper::Image { width: out_w, height: out_h, rgba })
}
