//! 엔진의 메시지 루프를 돌릴 때를 정하는 시계.
//!
//! CEF는 `external_message_pump`에서 "N ms 뒤에 일을 시켜 달라"고 알린다 (`Waker`). 앱은 그때 정확히 `pump()`를
//! 불러야 한다. 일정한 간격으로 잠깐씩 자며 돌리면 화면 갱신(BeginFrame)이 그 간격만큼 흔들려 영상 프레임이 떨어진다.
//! 알림이 오지 않아도 `max_idle`마다 한 번은 돌린다 (CEF 권장: 놓친 알림 대비).

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// 엔진이 바라는 것: 지금 돌려 달라 / 이때 돌려 달라 (둘은 따로 기억한다)
#[derive(Default)]
struct Due {
    now: bool,
    timer: Option<Instant>,
}

#[derive(Clone)]
pub struct PumpClock {
    inner: Arc<(Mutex<Due>, Condvar)>,
    max_idle: Duration,
}

impl PumpClock {
    pub fn new(max_idle: Duration) -> PumpClock {
        PumpClock { inner: Arc::new((Mutex::new(Due::default()), Condvar::new())), max_idle }
    }

    /// 엔진이 부르는 쪽 (CEF `on_schedule_message_pump_work`와 같은 규칙):
    /// 0이면 지금 한 번, 0보다 크면 그 시각으로 예약 (이전 예약은 바뀐다). "지금"은 예약을 지우지 않는다
    pub fn request(&self, delay: Duration) {
        let (m, cv) = &*self.inner;
        let mut due = m.lock().unwrap();
        if delay.is_zero() {
            due.now = true;
        } else {
            due.timer = Some(Instant::now() + delay);
        }
        cv.notify_all();
    }

    /// 앱이 부르는 쪽: 돌릴 때까지 (요청·예약 시각, 아니면 `max_idle`, 아니면 `until`) 기다린다.
    /// 엔진의 요청 때문에 깼으면 true
    pub fn wait(&self, until: Instant) -> bool {
        let (m, cv) = &*self.inner;
        let idle_end = (Instant::now() + self.max_idle).min(until);
        let mut due = m.lock().unwrap();
        loop {
            let now = Instant::now();
            if due.now {
                due.now = false;
                return true;
            }
            if let Some(t) = due.timer
                && t <= now
            {
                due.timer = None;
                return true;
            }
            let end = due.timer.map_or(idle_end, |t| t.min(idle_end));
            if now >= end {
                return false;
            }
            due = cv.wait_timeout(due, end - now).unwrap().0;
        }
    }
}

impl PumpClock {
    /// 앱의 이벤트 루프용 (막지 않는다): 지금 돌려야 하면 true, 그 요청을 지운다 ("지금"이 예약보다 먼저)
    pub fn take_due(&self, now: Instant) -> bool {
        let mut due = self.inner.0.lock().unwrap();
        if due.now {
            due.now = false;
            return true;
        }
        if due.timer.is_some_and(|t| t <= now) {
            due.timer = None;
            return true;
        }
        false
    }

    /// 다음에 돌릴 시각 ("지금" 요청이 있으면 지금). 없으면 `None` (앱은 자기 타이머·`max_idle`까지 잔다)
    pub fn next_due(&self) -> Option<Instant> {
        let due = self.inner.0.lock().unwrap();
        if due.now { Some(Instant::now()) } else { due.timer }
    }

    /// 알림이 없어도 이만큼마다 한 번은 돌린다
    pub fn max_idle(&self) -> Duration {
        self.max_idle
    }
}

/// 이것이 살아 있는 동안 OS가 타이머를 늦추지 않게 한다. 앱·측정 도구가 60fps로 화면을 부르려면 정확히 깨야 한다.
/// - Windows: 타이머 1ms 단위 (기본 15.6ms면 펌프의 대기가 한 틱씩 밀려 영상 프레임이 떨어진다)
/// - macOS: 이것을 만든 스레드(화면 루프)의 QoS를 사용자 상호작용으로 올리고, "지연에 민감한 사용자 작업"을 선언한다
///   (NSActivityLatencyCritical, 잠자기는 막지 않는다). 앞에 있지 않은 프로세스는 타이머 합치기로 깨는 시각이 최대
///   130ms까지 밀려, 측정 도구가 화면을 초당 25번밖에 부르지 못했다 (선언만으로는 그대로였다)
///
/// 크롬도 영상 재생 중에는 같은 일을 한다. 다른 OS는 할 일 없음
pub struct HighResTimer {
    #[cfg(target_os = "macos")]
    activity: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>,
}

impl HighResTimer {
    pub fn new() -> HighResTimer {
        // SAFETY: 1ms 요청, Drop에서 같은 값으로 짝을 맞춰 되돌린다
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::Media::timeBeginPeriod(1);
        }
        // SAFETY: 이 스레드 자신의 QoS만 바꾼다
        #[cfg(target_os = "macos")]
        unsafe {
            libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
        }
        HighResTimer {
            #[cfg(target_os = "macos")]
            activity: latency_critical_activity(),
        }
    }
}

#[cfg(target_os = "macos")]
fn latency_critical_activity()
-> objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>> {
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
    let options = NSActivityOptions::UserInitiatedAllowingIdleSystemSleep | NSActivityOptions::LatencyCritical;
    let reason = NSString::from_str("Eve: 화면을 주사율에 맞춰 그린다");
    NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &reason)
}

impl Drop for HighResTimer {
    fn drop(&mut self) {
        // SAFETY: new()의 timeBeginPeriod(1)과 짝
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::Media::timeEndPeriod(1);
        }
        // SAFETY: new()가 beginActivityWithOptions로 받은 바로 그 활동이다
        #[cfg(target_os = "macos")]
        unsafe {
            objc2_foundation::NSProcessInfo::processInfo().endActivity(&self.activity);
        }
    }
}

impl Default for HighResTimer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    // 위쪽 한계는 넉넉하게 둔다: CI 가상 머신(특히 macOS)은 짧은 대기를 수십 ms 늦게 깨운다.
    // 시험이 가르는 것은 "예약/알림으로 깼는가, 아니면 max_idle·far까지 잤는가"이고, 그 차이는 1초 이상이다
    use super::*;

    fn far() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    #[test]
    fn immediate_request_wakes_at_once() {
        let c = PumpClock::new(Duration::from_secs(2));
        c.request(Duration::ZERO);
        let t = Instant::now();
        assert!(c.wait(far()));
        assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
    }

    #[test]
    fn delayed_request_wakes_on_time_not_early() {
        let c = PumpClock::new(Duration::from_secs(2));
        c.request(Duration::from_millis(40));
        let t = Instant::now();
        assert!(c.wait(far()));
        let e = t.elapsed();
        assert!(e >= Duration::from_millis(39) && e < Duration::from_secs(1), "{e:?}");
    }

    #[test]
    fn request_from_another_thread_wakes_the_waiter() {
        let c = PumpClock::new(Duration::from_secs(5));
        let c2 = c.clone();
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            c2.request(Duration::ZERO);
        });
        let t = Instant::now();
        assert!(c.wait(far()));
        assert!(t.elapsed() < Duration::from_millis(500));
        h.join().unwrap();
    }

    #[test]
    fn immediate_request_keeps_the_pending_timer() {
        // CEF는 다음 화면(BeginFrame)을 16ms 뒤로 예약해 두고, 그 사이에 "지금"도 부른다. 예약을 잃으면 화면이 늦는다
        let c = PumpClock::new(Duration::from_secs(2));
        c.request(Duration::from_millis(40));
        c.request(Duration::ZERO);
        assert!(c.wait(far()));
        let t = Instant::now();
        assert!(c.wait(far()), "예약한 시각에 깨야 한다");
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    }

    #[test]
    fn later_timer_replaces_the_earlier_one() {
        // CEF 규칙 (cefclient의 외부 펌프와 같게): 새 예약은 이전 예약을 바꾼다
        let c = PumpClock::new(Duration::from_millis(300));
        c.request(Duration::from_millis(10));
        c.request(Duration::from_millis(60));
        let t = Instant::now();
        assert!(c.wait(far()));
        assert!(t.elapsed() >= Duration::from_millis(55), "{:?}", t.elapsed());
    }

    #[test]
    fn without_request_wakes_after_max_idle() {
        let c = PumpClock::new(Duration::from_millis(30));
        let t = Instant::now();
        assert!(!c.wait(far()));
        let e = t.elapsed();
        assert!(e >= Duration::from_millis(29) && e < Duration::from_secs(1), "{e:?}");
    }

    // Windows 전용: 다른 OS에서는 HighResTimer가 할 일이 없고, macOS CI 가상 머신은 짧은 대기를 원래 늦게 깨운다
    // (2ms × 20 = 175ms를 봤다. macOS 앱의 타이머 지연은 계획 2에서 따로 다룬다)
    #[cfg(windows)]
    #[test]
    fn short_waits_stay_short_with_high_res_timer() {
        // Windows 기본 타이머(15.6ms)면 20번 × 2ms 대기가 300ms를 넘는다
        let _t = HighResTimer::new();
        let c = PumpClock::new(Duration::from_millis(2));
        let t = Instant::now();
        for _ in 0..20 {
            c.wait(far());
        }
        assert!(t.elapsed() < Duration::from_millis(120), "{:?}", t.elapsed());
    }

    #[test]
    fn take_due_is_false_before_the_timer() {
        let c = PumpClock::new(Duration::from_secs(1));
        let t = Instant::now();
        c.request(Duration::from_millis(50));
        assert!(!c.take_due(t));
        assert!(c.take_due(t + Duration::from_millis(60)));
        assert!(!c.take_due(t + Duration::from_millis(70)), "예약은 한 번만");
    }

    #[test]
    fn take_due_true_for_immediate_then_false() {
        let c = PumpClock::new(Duration::from_secs(1));
        c.request(Duration::ZERO);
        let t = Instant::now();
        assert!(c.take_due(t));
        assert!(!c.take_due(t));
    }

    #[test]
    fn next_due_reports_earliest_of_now_and_timer() {
        let c = PumpClock::new(Duration::from_secs(1));
        assert_eq!(c.next_due(), None);
        let before = Instant::now();
        c.request(Duration::from_millis(50));
        let t = c.next_due().unwrap();
        assert!(t >= before + Duration::from_millis(50) && t < before + Duration::from_millis(500), "{t:?}");
        c.request(Duration::ZERO);
        assert!(c.next_due().unwrap() <= Instant::now());
        // "지금"을 처리해도 예약은 남는다
        assert!(c.take_due(Instant::now()));
        assert_eq!(c.next_due(), Some(t));
    }

    #[test]
    fn until_limits_the_wait() {
        let c = PumpClock::new(Duration::from_secs(5));
        let t = Instant::now();
        assert!(!c.wait(Instant::now() + Duration::from_millis(20)));
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    }
}
