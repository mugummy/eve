//! Eve 탭 수명 주기 (`docs/architecture.md` 3장).
//!
//! ```text
//! 활성 → 보임 → 백그라운드 → 동결 → 수면 → 보관
//! ```
//! 시간이 지나거나 메모리가 부족하면 오른쪽으로, 사용자가 탭을 보면 다시 활성으로 돌아온다.
//! 이 크레이트는 **결정만** 한다. 실제로 JS를 멈추거나 프로세스 메모리를 비우는 일은 엔진 계층이 한다.

use std::time::Duration;

pub type TabId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TabState {
    /// 포커스된 탭
    Active,
    /// 타일로 함께 화면에 보이는 탭
    Visible,
    /// 보이지 않음. 타이머를 묶고 rAF를 멈춘다
    Background,
    /// JS 정지, 캐시 반환. DOM은 남는다
    Frozen,
    /// 프로세스 메모리 해제. URL·스크롤·폼·썸네일만 디스크에
    Asleep,
    /// 목록에서도 숨김
    Archived,
}

impl TabState {
    /// 이 상태에서 대략 메모리를 얼마나 쓰는지의 순서 (클수록 많이 씀)
    pub fn weight(self) -> u8 {
        match self {
            TabState::Active | TabState::Visible => 4,
            TabState::Background => 3,
            TabState::Frozen => 2,
            TabState::Asleep | TabState::Archived => 0,
        }
    }
}

/// 잠들지 않게 막는 이유들
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Guards {
    pub playing_audio: bool,
    /// 영상 재생 중 (소리를 꺼도). 영상 탭은 절대 재우지 않는다
    pub playing_video: bool,
    pub sharing_screen: bool,
    pub form_dirty: bool,
    pub pinned_awake: bool,
}

impl Guards {
    pub fn any(&self) -> bool {
        self.playing_audio || self.playing_video || self.sharing_screen || self.form_dirty || self.pinned_awake
    }
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: TabId,
    pub state: TabState,
    /// 마지막으로 화면에 보였던 시각 (앱 시작 기준 경과 시간)
    pub last_seen: Duration,
    pub guards: Guards,
    /// 엔진이 알려준 이 탭의 비공유 메모리
    pub memory_bytes: u64,
}

/// 시간 기준 정책. 설정 → 메모리 → "안 쓰는 탭 재우기"가 `sleep_after`를 바꾼다.
#[derive(Clone, Copy, Debug)]
pub struct Policy {
    pub freeze_after: Duration,
    /// `None`이면 시간으로는 재우지 않는다 (메모리 압박 때만)
    pub sleep_after: Option<Duration>,
    pub archive_after: Option<Duration>,
}

impl Default for Policy {
    fn default() -> Self {
        Policy {
            freeze_after: Duration::from_secs(5 * 60),
            sleep_after: Some(Duration::from_secs(30 * 60)),
            archive_after: Some(Duration::from_secs(7 * 24 * 3600)),
        }
    }
}

/// 상태가 바뀐 탭과 그 방향. 엔진 계층이 이것을 보고 실제 동작을 한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transition {
    pub id: TabId,
    pub from: TabState,
    pub to: TabState,
}

#[derive(Default)]
pub struct Lifecycle {
    tabs: Vec<Tab>,
    pub policy: Policy,
}

impl Lifecycle {
    pub fn new(policy: Policy) -> Self {
        Lifecycle { tabs: Vec::new(), policy }
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn open(&mut self, id: TabId, now: Duration) {
        self.tabs.push(Tab {
            id,
            state: TabState::Background,
            last_seen: now,
            guards: Guards::default(),
            memory_bytes: 0,
        });
    }

    /// 잠든 채로 연다 (다시 켰을 때 복원한 탭: 볼 때까지 엔진에 올리지 않는다)
    pub fn open_asleep(&mut self, id: TabId, now: Duration) {
        self.open(id, now);
        if let Some(t) = self.get_mut(id) {
            t.state = TabState::Asleep;
        }
    }

    /// 상태를 직접 정한다 (사용자가 "이 탭 재우기"를 눌렀을 때 등)
    pub fn set_state(&mut self, id: TabId, state: TabState) {
        if let Some(t) = self.get_mut(id) {
            t.state = state;
        }
    }

    pub fn close(&mut self, id: TabId) {
        self.tabs.retain(|t| t.id != id);
    }

    pub fn set_guards(&mut self, id: TabId, guards: Guards) {
        if let Some(t) = self.get_mut(id) {
            t.guards = guards;
        }
    }

    pub fn set_memory(&mut self, id: TabId, bytes: u64) {
        if let Some(t) = self.get_mut(id) {
            t.memory_bytes = bytes;
        }
    }

    /// 사용자가 탭을 보게 됐다. `visible`은 타일로 함께 보이는 다른 탭들.
    pub fn focus(&mut self, id: TabId, visible: &[TabId], now: Duration) -> Vec<Transition> {
        let mut out = Vec::new();
        for t in &mut self.tabs {
            let to = if t.id == id {
                TabState::Active
            } else if visible.contains(&t.id) {
                TabState::Visible
            } else if matches!(t.state, TabState::Active | TabState::Visible) {
                TabState::Background
            } else {
                continue;
            };
            if matches!(to, TabState::Active | TabState::Visible)
                || matches!(t.state, TabState::Active | TabState::Visible)
            {
                t.last_seen = now;
            }
            if t.state != to {
                out.push(Transition { id: t.id, from: t.state, to });
                t.state = to;
            }
        }
        out
    }

    /// 시간이 흐른 만큼 탭을 한 단계씩 내린다.
    pub fn tick(&mut self, now: Duration) -> Vec<Transition> {
        let p = self.policy;
        let mut out = Vec::new();
        for t in &mut self.tabs {
            let idle = now.saturating_sub(t.last_seen);
            let next = match t.state {
                TabState::Background
                    if idle >= p.freeze_after
                        && !t.guards.playing_audio
                        && !t.guards.playing_video
                        && !t.guards.sharing_screen =>
                {
                    TabState::Frozen
                }
                TabState::Frozen if p.sleep_after.is_some_and(|d| idle >= d) && !t.guards.any() => TabState::Asleep,
                TabState::Asleep if p.archive_after.is_some_and(|d| idle >= d) => TabState::Archived,
                _ => continue,
            };
            out.push(Transition { id: t.id, from: t.state, to: next });
            t.state = next;
        }
        out
    }

    /// 메모리가 `budget`을 넘었을 때, 비용이 싼 것부터 내릴 탭을 고른다.
    ///
    /// 순서: 백그라운드 → 동결(오래 안 본 순) → 동결 탭 수면(오래 안 본 순).
    /// 지켜야 할 탭(소리 재생, 작성 중 등)은 건너뛴다.
    pub fn reclaim(&mut self, mut used: u64, budget: u64) -> Vec<Transition> {
        let mut out = Vec::new();
        if used <= budget {
            return out;
        }
        let mut order: Vec<usize> = (0..self.tabs.len()).collect();
        order.sort_by_key(|&i| self.tabs[i].last_seen);
        for step in [TabState::Background, TabState::Frozen] {
            for &i in &order {
                if used <= budget {
                    return out;
                }
                let t = &mut self.tabs[i];
                if t.state != step {
                    continue;
                }
                let to = match step {
                    TabState::Background
                        if !t.guards.playing_audio && !t.guards.playing_video && !t.guards.sharing_screen =>
                    {
                        TabState::Frozen
                    }
                    TabState::Frozen if !t.guards.any() => TabState::Asleep,
                    _ => continue,
                };
                // 동결은 대략 절반, 수면은 거의 전부를 돌려받는다고 본다
                let freed = if to == TabState::Frozen { t.memory_bytes / 2 } else { t.memory_bytes };
                used = used.saturating_sub(freed);
                out.push(Transition { id: t.id, from: t.state, to });
                t.state = to;
            }
        }
        out
    }

    /// 사용자가 "안 쓰는 탭 지금 재우기"를 눌렀을 때.
    pub fn sleep_all_unused(&mut self) -> Vec<Transition> {
        let mut out = Vec::new();
        for t in &mut self.tabs {
            if matches!(t.state, TabState::Background | TabState::Frozen) && !t.guards.any() {
                out.push(Transition { id: t.id, from: t.state, to: TabState::Asleep });
                t.state = TabState::Asleep;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mins(m: u64) -> Duration {
        Duration::from_secs(m * 60)
    }

    fn setup() -> Lifecycle {
        let mut l = Lifecycle::new(Policy::default());
        for id in 1..=3 {
            l.open(id, mins(0));
        }
        l.focus(1, &[], mins(0));
        l
    }

    #[test]
    fn restored_tabs_sleep_until_focused() {
        let mut l = Lifecycle::new(Policy::default());
        l.open_asleep(7, mins(0));
        assert_eq!(l.get(7).unwrap().state, TabState::Asleep);
        l.focus(7, &[], mins(1));
        assert_eq!(l.get(7).unwrap().state, TabState::Active);
        l.set_state(7, TabState::Asleep);
        assert_eq!(l.get(7).unwrap().state, TabState::Asleep);
    }

    #[test]
    fn focus_makes_active_and_demotes_previous() {
        let mut l = setup();
        let tr = l.focus(2, &[3], mins(1));
        assert_eq!(l.get(2).unwrap().state, TabState::Active);
        assert_eq!(l.get(3).unwrap().state, TabState::Visible);
        assert_eq!(l.get(1).unwrap().state, TabState::Background);
        assert!(tr.contains(&Transition { id: 1, from: TabState::Active, to: TabState::Background }));
    }

    #[test]
    fn ages_step_by_step_over_time() {
        let mut l = setup();
        assert!(l.tick(mins(4)).is_empty());
        assert_eq!(l.tick(mins(6)).len(), 2); // 2·3번 탭 동결
        assert_eq!(l.get(2).unwrap().state, TabState::Frozen);
        l.tick(mins(31));
        assert_eq!(l.get(2).unwrap().state, TabState::Asleep);
        assert_eq!(l.get(1).unwrap().state, TabState::Active, "보고 있는 탭은 그대로");
    }

    #[test]
    fn guards_keep_tabs_awake() {
        let mut l = setup();
        l.set_guards(2, Guards { playing_audio: true, ..Guards::default() });
        l.set_guards(3, Guards { form_dirty: true, ..Guards::default() });
        l.tick(mins(6));
        l.tick(mins(40));
        assert_eq!(l.get(2).unwrap().state, TabState::Background, "소리 나는 탭은 동결도 안 함");
        assert_eq!(l.get(3).unwrap().state, TabState::Frozen, "작성 중인 탭은 동결까지만");
    }

    #[test]
    fn muted_video_keeps_the_tab_awake() {
        let mut l = setup();
        l.set_guards(2, Guards { playing_video: true, ..Guards::default() });
        assert!(Guards { playing_video: true, ..Guards::default() }.any());
        l.tick(mins(6));
        l.tick(mins(40));
        assert_eq!(l.get(2).unwrap().state, TabState::Background, "영상 탭은 소리를 꺼도 동결·재우기 안 함");
    }

    #[test]
    fn reclaim_frees_cheapest_first_and_stops_at_budget() {
        let mut l = setup();
        for (id, mb) in [(1, 300), (2, 200), (3, 100)] {
            l.set_memory(id, mb << 20);
        }
        l.focus(1, &[], mins(10)); // 2·3번은 0분에 마지막으로 봄
        let tr = l.reclaim(600 << 20, 450 << 20);
        // 600MB → 2번 동결(-100) → 3번 동결(-50) = 450MB, 예산 도달
        assert_eq!(tr.len(), 2);
        assert!(tr.iter().all(|t| t.to == TabState::Frozen));
        assert_eq!(l.get(1).unwrap().state, TabState::Active);
    }

    #[test]
    fn sleep_all_respects_guards() {
        let mut l = setup();
        l.set_guards(3, Guards { sharing_screen: true, ..Guards::default() });
        let tr = l.sleep_all_unused();
        assert_eq!(tr, vec![Transition { id: 2, from: TabState::Background, to: TabState::Asleep }]);
    }

    #[test]
    fn disabled_sleep_policy_never_sleeps_by_time() {
        let mut l = Lifecycle::new(Policy { sleep_after: None, ..Policy::default() });
        l.open(1, mins(0));
        l.tick(mins(10));
        l.tick(mins(600));
        assert_eq!(l.get(1).unwrap().state, TabState::Frozen);
    }
}
