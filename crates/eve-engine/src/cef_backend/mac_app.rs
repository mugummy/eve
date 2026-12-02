//! macOS: CEF가 요구하는 앱 객체 (`NSApplication` + `CefAppProtocol`).
//!
//! CEF는 `initialize` 전에 이 프로토콜을 구현한 `NSApp`이 있어야 한다 (CEF의 cefsimple·cefclient와 같다).
//! 창 있는 앱은 winit이 `NSApp`을 만들지만, 창 없는 도구(측정·스크린샷)는 아무도 만들지 않아
//! macOS에서 GPU 프로세스가 시작하자마자 죽고 브라우저가 끝났다 ("GPU process isn't usable").

use std::sync::atomic::{AtomicBool, Ordering};

use cef::application_mac::{CefAppProtocol, CrAppControlProtocol, CrAppProtocol};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol};
use objc2::{define_class, msg_send, ClassType, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEvent, NSResponder};
use objc2_foundation::NSObject;

/// 앱이 지금 이벤트를 보내는 중인가 (`isHandlingSendEvent`). 앱 객체는 하나뿐이라 전역으로 둔다
static HANDLING: AtomicBool = AtomicBool::new(false);

define_class!(
    // SAFETY: NSApplication은 하위 클래스를 허용하고, 이 클래스는 Drop을 구현하지 않는다
    #[unsafe(super(NSApplication, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "EveCefApplication"]
    struct EveApplication;

    impl EveApplication {
        /// 이벤트를 보내는 동안 표시한다 (CEF의 CefScopedSendingEvent와 같다)
        #[unsafe(method(sendEvent:))]
        fn __send_event(&self, event: &NSEvent) {
            let before = HANDLING.swap(true, Ordering::Relaxed);
            // SAFETY: 부모 클래스(NSApplication)의 sendEvent:에 같은 인자를 넘긴다
            let _: () = unsafe { msg_send![super(self), sendEvent: event] };
            HANDLING.store(before, Ordering::Relaxed);
        }
    }

    unsafe impl NSObjectProtocol for EveApplication {}

    unsafe impl CrAppProtocol for EveApplication {
        #[unsafe(method(isHandlingSendEvent))]
        fn __is_handling_send_event(&self) -> Bool {
            Bool::new(HANDLING.load(Ordering::Relaxed))
        }
    }

    unsafe impl CrAppControlProtocol for EveApplication {
        #[unsafe(method(setHandlingSendEvent:))]
        fn __set_handling_send_event(&self, handling: Bool) {
            HANDLING.store(handling.as_bool(), Ordering::Relaxed);
        }
    }

    unsafe impl CefAppProtocol for EveApplication {}
);

/// `NSApp`이 없으면 CEF용 앱 객체를 만든다. 이미 있으면 (winit 등) 그대로 둔다.
/// 주 스레드에서 `CefEngine::start` 전에 불러야 한다. 주 스레드가 아니면 아무것도 하지 않는다
pub fn ensure_app() {
    if MainThreadMarker::new().is_none() {
        return;
    }
    // SAFETY: sharedApplication은 NSApp이 없을 때만 받는 클래스로 만들고, 있으면 그것을 돌려준다
    let _app: Retained<NSApplication> = unsafe { msg_send![EveApplication::class(), sharedApplication] };
}
