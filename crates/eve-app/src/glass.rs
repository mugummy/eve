//! 창 유리: 창 틀(사이드바·탭 줄·테두리) 뒤로 실제 바탕화면이 비치게 한다.
//!
//! - Windows: Acrylic (뒤에 있는 것을 흐리게). 안 되면 DWM 흐림
//! - macOS: NSVisualEffectView (vibrancy)
//! - 그 밖(리눅스): 흐림을 해 줄 OS 기능이 없어 끈다. `EVE_GLASS=1`이면 합성기가 있을 때 투명만 (시험용)
//!
//! 창은 투명하게 만들고(`with_transparent`), 앱은 창 틀 바탕을 거의 투명한 테마 색으로 칠한다.

use winit::window::Window;

/// 이 OS에서 창 유리를 쓸 수 있는가 (창을 만들기 전에 투명 창으로 만들지 정한다)
pub fn available() -> bool {
    cfg!(any(target_os = "windows", target_os = "macos")) || std::env::var_os("EVE_GLASS").is_some()
}

/// OS 흐림 효과를 켠다. 됐으면 true
pub fn apply(window: &Window) -> bool {
    #[cfg(target_os = "windows")]
    {
        let tint = Some((18, 18, 22, 0));
        window_vibrancy::apply_acrylic(window, tint).or_else(|_| window_vibrancy::apply_blur(window, tint)).is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        use window_vibrancy::{NSVisualEffectMaterial, NSVisualEffectState};
        window_vibrancy::apply_vibrancy(
            window,
            NSVisualEffectMaterial::UnderWindowBackground,
            Some(NSVisualEffectState::Active),
            None,
        )
        .is_ok()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = window;
        std::env::var_os("EVE_GLASS").is_some()
    }
}

/// OS 흐림 효과를 끈다
pub fn clear(window: &Window) {
    #[cfg(target_os = "windows")]
    {
        let _ = window_vibrancy::clear_acrylic(window);
        let _ = window_vibrancy::clear_blur(window);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = window_vibrancy::clear_vibrancy(window);
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = window;
    }
}
