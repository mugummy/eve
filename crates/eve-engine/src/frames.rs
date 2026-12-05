//! 다음 화면을 부를 때 (외부 화면 박자, external begin frame).
//!
//! CEF 안의 타이머(최대 60fps)로 화면을 만들지 않고, 앱이 모니터 주사율(60·120·144Hz)에 맞춰 직접 부른다 (설계 9).
//! - 활성: 최근 `ACTIVE_FOR` 안에 새 화면·입력·불러오기·소리가 있었으면 주사율마다
//! - 한가함: 그렇지 않으면 `IDLE_EVERY`마다 (스스로 움직이기 시작한 페이지를 놓치지 않게)
//! - 멈춤: 창이 최소화되거나 가려지면 부르지 않는다 (CPU 0)

use std::time::{Duration, Instant};

/// 마지막 활동 뒤 이만큼은 주사율대로 부른다
pub const ACTIVE_FOR: Duration = Duration::from_secs(1);
/// 한가할 때 부르는 간격
pub const IDLE_EVERY: Duration = Duration::from_millis(100);
/// 활동 중에 알림 없이도 엔진을 돌리는 간격 (CEF 권장값)
pub const PUMP_ACTIVE: Duration = Duration::from_millis(33);
/// 창이 안 보일 때 알림 없이도 엔진을 돌리는 간격
pub const PUMP_HIDDEN: Duration = Duration::from_millis(500);

#[derive(Clone, Debug)]
pub struct FrameDriver {
    frame: Duration,
    last_activity: Option<Instant>,
    next: Option<Instant>,
    paused: bool,
}

impl FrameDriver {
    pub fn new(refresh_hz: f64) -> FrameDriver {
        FrameDriver { frame: period(refresh_hz), last_activity: None, next: None, paused: false }
    }

    /// 새 화면·입력·불러오는 중·소리: 주사율대로 부르고, 다음 화면은 바로
    pub fn activity(&mut self, now: Instant) {
        self.last_activity = Some(now);
        self.next = Some(self.next.map_or(now, |n| n.min(now)));
    }

    /// 지금 화면을 불러야 하면 참 (그리고 다음 시각을 잡는다)
    pub fn due(&mut self, now: Instant) -> bool {
        if self.paused || self.next.is_some_and(|n| now < n) {
            return false;
        }
        let active = self.last_activity.is_some_and(|a| now.saturating_duration_since(a) < ACTIVE_FOR);
        let step = if active { self.frame } else { IDLE_EVERY };
        // 박자가 밀리지 않게 이전 예정 시각에서 더한다. 늦었으면 지난 박자는 건너뛰고 지금 뒤의 첫 박자에
        // (늦은 시각부터 한 박자를 더 기다리면 그리기가 느린 GPU에서 화면을 부르는 수가 계속 줄었다)
        let base = self.next.unwrap_or(now);
        let mut next = base + step;
        if next <= now {
            let missed = (now - base).as_nanos() / step.as_nanos().max(1);
            next = base + step * (missed as u32 + 1);
        }
        self.next = Some(next);
        true
    }

    /// 최근에 활동이 있었다 (주사율대로 부르는 중)
    pub fn active(&self, now: Instant) -> bool {
        self.last_activity.is_some_and(|a| now.saturating_duration_since(a) < ACTIVE_FOR)
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// 엔진의 알림이 없어도 엔진을 돌릴 간격 (놓친 알림 대비): 활동 중이면 CEF 권장값 33ms,
    /// 한가하면 화면 박자와 같은 100ms, 창이 안 보이면 0.5초. 엔진이 바라는 일은 알림으로 바로 깨운다
    pub fn pump_idle(&self, now: Instant) -> Duration {
        if self.paused {
            PUMP_HIDDEN
        } else if self.active(now) {
            PUMP_ACTIVE
        } else {
            IDLE_EVERY
        }
    }

    /// 다음에 부를 시각. 멈췄거나 아직 한 번도 안 불렀으면 `None` (`due`를 불러 본다)
    pub fn next_at(&self) -> Option<Instant> {
        if self.paused { None } else { self.next }
    }

    /// 창이 최소화·가려지면 멈춘다. 다시 보이면 바로 한 번. 다시 보이게 된 순간이면 참
    pub fn set_paused(&mut self, paused: bool) -> bool {
        let resumed = self.paused && !paused;
        if resumed {
            self.next = None;
        }
        self.paused = paused;
        resumed
    }

    /// 모니터가 바뀌면 (이미 잡힌 다음 시각 뒤부터)
    pub fn set_refresh(&mut self, hz: f64) {
        self.frame = period(hz);
    }
}

fn period(hz: f64) -> Duration {
    Duration::from_secs_f64(1.0 / hz.clamp(1.0, 1000.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pump_wakes_less_when_idle_or_hidden() {
        let t = Instant::now();
        let mut d = FrameDriver::new(60.0);
        assert_eq!(d.pump_idle(t), IDLE_EVERY, "아무 일도 없으면 한가함");
        d.activity(t);
        assert_eq!(d.pump_idle(t + Duration::from_millis(500)), PUMP_ACTIVE);
        assert_eq!(d.pump_idle(t + ACTIVE_FOR + Duration::from_millis(1)), IDLE_EVERY);
        d.set_paused(true);
        assert_eq!(d.pump_idle(t), PUMP_HIDDEN, "최소화·가려짐");
    }

    fn ms(n: f64) -> Duration {
        Duration::from_secs_f64(n / 1000.0)
    }

    /// t0부터 `until_ms`까지 1ms씩 가며 `due`가 참이었던 시각(ms)
    fn ticks(d: &mut FrameDriver, t0: Instant, from_ms: u64, until_ms: u64) -> Vec<u64> {
        (from_ms..until_ms).filter(|&m| d.due(t0 + Duration::from_millis(m))).collect()
    }

    #[test]
    fn active_driver_ticks_at_refresh_rate() {
        let t0 = Instant::now();
        let mut d = FrameDriver::new(60.0);
        d.activity(t0);
        let t = ticks(&mut d, t0, 0, 100);
        // 0, 16.7, 33.3, 50, 66.7, 83.3 → 1ms 단위로는 0, 17, 34, 50, 67, 84
        assert_eq!(t.len(), 6, "{t:?}");
        for w in t.windows(2) {
            assert!((16..=17).contains(&(w[1] - w[0])), "{t:?}");
        }
    }

    #[test]
    fn idle_driver_ticks_every_100ms() {
        let t0 = Instant::now();
        let mut d = FrameDriver::new(60.0);
        d.activity(t0);
        let start = ACTIVE_FOR.as_millis() as u64 + 50;
        let _ = ticks(&mut d, t0, 0, start);
        let t = ticks(&mut d, t0, start, start + 500);
        assert!((4..=6).contains(&t.len()), "{t:?}");
        for w in t.windows(2) {
            assert_eq!(w[1] - w[0], IDLE_EVERY.as_millis() as u64, "{t:?}");
        }
    }

    #[test]
    fn activity_returns_to_full_rate() {
        let t0 = Instant::now();
        let mut d = FrameDriver::new(60.0);
        let _ = ticks(&mut d, t0, 0, 300); // 한가함
        let now = t0 + ms(305.0);
        d.activity(now);
        assert!(d.due(now), "활동이 생기면 바로 한 번");
        assert!(!d.due(now + ms(10.0)));
        assert!(d.due(now + ms(17.0)), "그다음은 주사율대로");
    }

    #[test]
    fn paused_driver_is_never_due() {
        let t0 = Instant::now();
        let mut d = FrameDriver::new(60.0);
        d.activity(t0);
        let _ = d.set_paused(true);
        assert!(ticks(&mut d, t0, 0, 500).is_empty());
        assert_eq!(d.next_at(), None);
        let _ = d.set_paused(false);
        assert!(d.due(t0 + ms(501.0)), "다시 보이면 바로 그린다");
    }

    #[test]
    fn a_late_tick_keeps_the_beat() {
        // 그리기가 길어 25ms 늦게 왔어도 다음 화면은 원래 박자(33.3ms)에: 늦은 시각부터 한 박자를 더 기다리면
        // 화면을 부르는 수가 계속 줄어든다 (느린 GPU에서 초당 15번까지 떨어졌다)
        let t0 = Instant::now();
        let mut d = FrameDriver::new(60.0);
        d.activity(t0);
        assert!(d.due(t0));
        assert!(d.due(t0 + ms(25.0)), "늦게 와도 그 자리에서 한 번");
        let next = d.next_at().unwrap().duration_since(t0).as_secs_f64() * 1000.0;
        assert!((next - 33.33).abs() < 0.5, "다음은 원래 박자: {next}ms");
        // 여러 박자를 놓치면 지난 박자는 건너뛰고 다음 박자에
        assert!(d.due(t0 + ms(80.0)));
        let next = d.next_at().unwrap().duration_since(t0).as_secs_f64() * 1000.0;
        assert!((next - 83.33).abs() < 0.5, "건너뛴 뒤 다음 박자: {next}ms");
    }

    #[test]
    fn resuming_is_reported_once() {
        // 다시 보이게 된 순간에만 참: 앱이 그때 바뀐 것이 없는 페이지도 한 번 다시 그리게 한다
        let mut d = FrameDriver::new(60.0);
        assert!(!d.set_paused(false));
        assert!(!d.set_paused(true));
        assert!(!d.set_paused(true));
        assert!(d.set_paused(false));
        assert!(!d.set_paused(false));
    }

    #[test]
    fn refresh_change_applies_next_tick() {
        let t0 = Instant::now();
        let mut d = FrameDriver::new(60.0);
        d.activity(t0);
        assert!(d.due(t0));
        d.set_refresh(144.0);
        // 이미 잡힌 다음 시각(16.7ms)은 그대로, 그 뒤부터 6.9ms 간격
        let t = ticks(&mut d, t0, 1, 40);
        assert_eq!(t[0], 17, "{t:?}");
        assert!((6..=7).contains(&(t[1] - t[0])), "{t:?}");
    }

    #[test]
    fn next_at_is_the_next_tick() {
        let t0 = Instant::now();
        let mut d = FrameDriver::new(50.0);
        d.activity(t0);
        assert!(d.due(t0));
        assert_eq!(d.next_at(), Some(t0 + ms(20.0)));
    }
}
