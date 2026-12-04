//! 확장 실행기(`eve-ext`)를 브라우저에 잇는다: 사건 보내기, 요청 처리, 저장소 파일, 확장 UI.
//!
//! 사건은 큐에 쌓았다가 루프마다 최대 [`BATCH`]개만 처리한다 (확장끼리 사건을 주고받아도 화면이 멈추지 않게).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eve_ext::{Event, Request, TabInfo, World};
use eve_ui::{Command, ExtBarView, ExtEntryView, ExtNodeView};
use serde_json::Value;
use url::Url;

use eve_engine::Engine;

use super::Browser;
use crate::tabs::{Tab, TabId};

/// 한 루프에 처리하는 확장 사건 최대 수
pub(super) const BATCH: usize = 64;
/// 큐에 쌓아 두는 최대 사건 수 (넘으면 오래된 것부터 버린다)
const QUEUE_MAX: usize = 1000;

/// 공간 하나: (이름, [(탭, 주소, 제목)])
pub(super) type SpaceTabs = (String, Vec<(TabId, String, String)>);

/// 확장 요청을 브라우저에서 할 일로 바꾼 것 (탭은 있는 것만, 공간은 번호로)
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Open { url: String, background: bool, space: Option<usize> },
    Close(TabId),
    Activate(TabId),
    Move(TabId, usize),
    Mute(TabId, bool),
    Notify(String),
}

/// 공간별 (이름, [(탭, 주소, 제목)]) → 확장에 보일 상태. 활성 탭은 지금 공간의 것만
pub(super) fn world_of(spaces: &[SpaceTabs], cur: usize, active: Option<TabId>) -> World {
    let mut w = World {
        spaces: spaces.iter().map(|(n, _)| n.clone()).collect(),
        current_space: spaces.get(cur).map(|(n, _)| n.clone()).unwrap_or_default(),
        tabs: vec![],
    };
    for (i, (name, tabs)) in spaces.iter().enumerate() {
        for (id, url, title) in tabs {
            w.tabs.push(TabInfo {
                id: *id,
                url: url.clone(),
                title: title.clone(),
                space: name.clone(),
                active: i == cur && active == Some(*id),
            });
        }
    }
    w
}

pub(super) fn plan(r: Request, w: &World) -> Option<Act> {
    let has = |id: u64| w.tabs.iter().any(|t| t.id == id);
    let space_of = |name: &str| w.spaces.iter().position(|s| s == name);
    Some(match r {
        Request::Open { url, background, space } => {
            let u = Url::parse(&url).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())?;
            let space = match space {
                Some(n) => Some(space_of(&n)?),
                None => None,
            };
            Act::Open { url: u.to_string(), background, space }
        }
        Request::Close(id) if has(id) => Act::Close(id),
        Request::Activate(id) if has(id) => Act::Activate(id),
        Request::Move { tab, space } => {
            let s = space_of(&space)?;
            let now = &w.tabs.iter().find(|t| t.id == tab)?.space;
            if *now == space {
                return None;
            }
            Act::Move(tab, s)
        }
        Request::Mute { tab, on } if has(tab) => Act::Mute(tab, on),
        Request::Notify(t) => Act::Notify(t),
        _ => return None,
    })
}

/// Ctrl+Shift와 함께 누른 글자·숫자 키 → 확장 단축키 글자
pub(super) fn key_char(code: winit::keyboard::KeyCode) -> Option<char> {
    let name = format!("{code:?}");
    let rest = name.strip_prefix("Key").or_else(|| name.strip_prefix("Digit"))?;
    let mut cs = rest.chars();
    match (cs.next(), cs.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase()),
        _ => None,
    }
}

/// 한 루프에서 확장 사건에 쓰는 최대 시간 (넘으면 남은 사건은 다음 루프로: 화면이 멈추지 않게)
pub(super) const PUMP_BUDGET: Duration = Duration::from_millis(20);

/// `pop`이 내주는 것을 최대 [`BATCH`]개, `budget`을 넘기 전까지 `f`로 처리한다 (적어도 하나는 처리)
pub(super) fn drain_within<S, T>(
    s: &mut S,
    mut pop: impl FnMut(&mut S) -> Option<T>,
    budget: Duration,
    mut f: impl FnMut(&mut S, T),
) {
    let start = Instant::now();
    for _ in 0..BATCH {
        let Some(x) = pop(s) else { break };
        f(s, x);
        if start.elapsed() >= budget {
            break;
        }
    }
}

/// 확장 저장소 파일 (`<프로필>/ext-data/<id>.json`). id의 파일 이름에 못 쓰는 글자는 바꾼다
pub(super) fn data_path(dir: &Path, id: &str) -> PathBuf {
    let safe: String =
        id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    dir.join("ext-data").join(format!("{safe}.json"))
}

/// 저장소 파일을 읽는다. 없거나 깨졌으면 빈 저장소
pub(super) fn read_data(p: &Path) -> Value {
    std::fs::read_to_string(p)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Default::default()))
}

pub(super) fn write_data(p: &Path, v: &Value) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, serde_json::to_string(v).unwrap_or_else(|_| "{}".into()))
}

fn node_view(n: eve_ext::Node) -> ExtNodeView {
    match n {
        eve_ext::Node::Text(t) => ExtNodeView::Text(t),
        eve_ext::Node::Button { id, label } => ExtNodeView::Button { id, label },
        eve_ext::Node::Toggle { id, label, on } => ExtNodeView::Toggle { id, label, on },
        eve_ext::Node::Input { id, placeholder, value } => ExtNodeView::Input { id, placeholder, value },
        eve_ext::Node::Item { id, label, detail } => ExtNodeView::Item { id, label, detail },
    }
}

impl Browser {
    fn ext_name(&self, id: &str) -> String {
        self.exts.iter().find(|e| e.id == id).map(|e| e.name.clone()).unwrap_or_else(|| id.to_string())
    }

    fn tab_info(&self, t: &Tab) -> (TabId, String, String) {
        let s = self.pages.state(t.id);
        let url = s.map(|s| s.url.clone()).filter(|u| !u.is_empty()).unwrap_or_else(|| t.url.clone());
        let title = s.map(|s| s.title.clone()).filter(|u| !u.is_empty()).unwrap_or_else(|| t.title.clone());
        (t.id, url, title)
    }

    /// 확장에 보일 지금 상태
    pub(super) fn ext_world(&self) -> World {
        let spaces: Vec<SpaceTabs> = self
            .spaces
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let tabs = if i == self.cur_space { &self.tabs } else { &s.tabs };
                (s.name.clone(), tabs.iter().map(|t| self.tab_info(t)).collect())
            })
            .collect();
        world_of(&spaces, self.cur_space, self.tabs.get(self.active).map(|t| t.id))
    }

    /// 사건을 큐에 넣는다 (`None`이면 모든 확장에)
    pub(super) fn ext_event(&mut self, target: Option<String>, ev: Event) {
        if self.ext_queue.len() >= QUEUE_MAX {
            self.ext_queue.pop_front();
        }
        self.ext_queue.push_back((target, ev));
    }

    fn tab_event(&mut self, id: TabId, created: bool) {
        let w = self.ext_world();
        if let Some(t) = w.tabs.into_iter().find(|t| t.id == id) {
            self.ext_event(None, if created { Event::TabCreated(t) } else { Event::TabUpdated(t) });
        }
    }

    pub(super) fn ext_tab_created(&mut self, id: TabId) {
        self.tab_event(id, true);
    }

    pub(super) fn ext_tab_updated(&mut self, id: TabId) {
        self.tab_event(id, false);
    }

    /// 확장 하나를 실행기에 올린다 (켜져 있고 브라우저 코드가 있을 때만)
    pub(super) fn ext_load(&mut self, i: usize) {
        let Some(e) = self.exts.get(i) else { return };
        let Some(spec) = e.spec().filter(|_| e.enabled) else { return };
        let data = self.dir.as_deref().map(|d| read_data(&data_path(d, &e.id))).unwrap_or(Value::Null);
        let name = e.name.clone();
        if let Err(err) = self.ext_host.load(spec, data) {
            self.note = Some((format!("확장 '{name}'을(를) 시작하지 못했습니다: {err}"), Instant::now()));
        }
    }

    pub(super) fn ext_unload(&mut self, id: &str) {
        self.ext_host.unload(id);
        self.ext_queue.retain(|(t, _)| t.as_deref() != Some(id));
    }

    /// 지운 확장의 저장소 파일도 지운다
    pub(super) fn ext_forget(&mut self, id: &str) {
        self.ext_unload(id);
        if let Some(d) = self.dir.as_deref() {
            let _ = std::fs::remove_file(data_path(d, id));
        }
    }

    /// 루프마다: 예약 → 사건 (최대 64개) → 요청 처리 → 오류로 꺼진 확장 → 저장
    pub(super) fn ext_pump(&mut self) {
        if !self.ext_started {
            self.ext_started = true;
            for i in 0..self.exts.len() {
                self.ext_load(i);
            }
        }
        if self.ext_host.ids().is_empty() {
            self.ext_queue.clear();
            return;
        }
        let world = self.ext_world();
        let reqs: Vec<(String, Request)> = self.ext_host.tick(Instant::now(), &world);
        let busy = !self.ext_queue.is_empty() || !reqs.is_empty();
        for (id, r) in reqs {
            self.ext_apply(&id, r);
        }
        drain_within(
            self,
            |b| b.ext_queue.pop_front(),
            PUMP_BUDGET,
            |b, (target, ev)| {
                let world = b.ext_world();
                let reqs: Vec<(String, Request)> = match target {
                    Some(id) => b.ext_host.dispatch(&id, &ev, &world).into_iter().map(|r| (id.clone(), r)).collect(),
                    None => b.ext_host.broadcast(&ev, &world),
                };
                for (id, r) in reqs {
                    b.ext_apply(&id, r);
                }
            },
        );
        let faults = self.ext_host.take_faults();
        if !faults.is_empty() {
            for (id, msg) in &faults {
                let name = self.ext_name(id);
                eprintln!("확장 {id} 끔: {msg}");
                self.note = Some((format!("확장 '{name}'이(가) 계속 오류를 내서 껐습니다"), Instant::now()));
                if let Some(e) = self.exts.iter_mut().find(|e| &e.id == id) {
                    e.enabled = false;
                }
            }
            self.save_extensions();
        }
        if let Some(d) = self.dir.clone() {
            for (id, v) in self.ext_host.take_dirty() {
                if let Err(e) = write_data(&data_path(&d, &id), &v) {
                    eprintln!("확장 저장소를 쓰지 못했습니다 ({id}): {e}");
                }
            }
        }
        // 사건이 있었을 때만 다시 그린다 (패널이 바뀌었을 수 있다). 할 일 없는 루프는 CPU를 쓰지 않게
        if busy || !faults.is_empty() {
            self.window.request_redraw();
        }
    }

    fn ext_apply(&mut self, ext: &str, r: Request) {
        let world = self.ext_world();
        let Some(act) = plan(r, &world) else { return };
        match act {
            Act::Open { url, background, space } => {
                let Ok(u) = Url::parse(&url) else { return };
                match space {
                    Some(s) if s != self.cur_space => {
                        // 다른 공간: 잠든 탭으로 (그 공간에 들어가면 불러온다)
                        let id = self.alloc_id();
                        self.life.open_asleep(id, Duration::ZERO);
                        self.spaces[s].tabs.push(Tab::asleep(id, u.to_string(), String::new()));
                        self.ext_tab_created(id);
                    }
                    _ if background => {
                        let t = self.make_tab(u);
                        let id = t.id;
                        self.tabs.push(t);
                        self.ext_tab_created(id);
                    }
                    _ => self.new_tab(u),
                }
            }
            Act::Close(id) => {
                if let Some(i) = self.index_of(id) {
                    // 마지막 탭을 닫아 창이 닫히지 않게
                    if self.tabs.len() > 1 || self.spaces.len() > 1 {
                        let _ = self.close_tab(i);
                    }
                } else if let Some(s) = self.spaces.iter().position(|s| s.tabs.iter().any(|t| t.id == id)) {
                    self.spaces[s].tabs.retain(|t| t.id != id);
                    self.spaces[s].tiles.retain(|t| *t != id);
                    self.life.close(id);
                    self.close_page_of(id);
                    self.ext_event(None, Event::TabClosed(id));
                }
            }
            Act::Activate(id) => {
                if self.index_of(id).is_none()
                    && let Some(s) = self.spaces.iter().position(|s| s.tabs.iter().any(|t| t.id == id))
                {
                    self.switch_space(s);
                }
                if let Some(i) = self.index_of(id) {
                    self.activate(i);
                }
            }
            Act::Move(id, s) => self.move_tab_to_space(id, s),
            Act::Mute(id, on) => {
                if on {
                    self.muted.insert(id);
                } else {
                    self.muted.remove(&id);
                }
                if let Some(p) = self.pages.page(id) {
                    self.pages.engine.set_muted(p, on);
                }
            }
            Act::Notify(text) => {
                let name = self.ext_name(ext);
                self.note = Some((format!("{name}: {text}"), Instant::now()));
            }
        }
    }

    /// 탭을 다른 공간 끝으로 옮긴다. 지금 공간의 마지막 탭은 옮기지 않는다
    pub(super) fn move_tab_to_space(&mut self, id: TabId, s: usize) {
        if s >= self.spaces.len() {
            return;
        }
        if let Some(i) = self.index_of(id) {
            if s == self.cur_space || self.tabs.len() == 1 {
                return;
            }
            let t = self.tabs.remove(i);
            self.tiles.retain(|x| *x != id);
            if self.tiles.len() < 2 {
                self.tiles.clear();
            }
            if let Some(p) = t.page {
                self.focus_page(Some(p), false);
                if self.shown.remove(&p) {
                    self.pages.engine.set_visible(p, false);
                }
            }
            let mut t = t;
            t.stack = None;
            self.spaces[s].tabs.push(t);
            let next = if i < self.active || self.active >= self.tabs.len() {
                self.active.saturating_sub(1)
            } else {
                self.active
            };
            self.active = usize::MAX;
            self.activate(next.min(self.tabs.len() - 1));
        } else if let Some(from) = self.spaces.iter().position(|sp| sp.tabs.iter().any(|t| t.id == id)) {
            let Some(k) = self.spaces[from].tabs.iter().position(|t| t.id == id) else { return };
            let mut t = self.spaces[from].tabs.remove(k);
            t.stack = None;
            self.spaces[from].tiles.retain(|x| *x != id);
            if s == self.cur_space {
                self.tabs.push(t);
            } else {
                self.spaces[s].tabs.push(t);
            }
        }
        self.window.request_redraw();
    }

    /// 확장 버튼·패널·팔레트 명령 (보여 줄 것이 없으면 None)
    pub(super) fn ext_bar(&self) -> Option<ExtBarView> {
        let mut v = ExtBarView::default();
        for id in self.ext_host.ids() {
            let Some(ui) = self.ext_host.ui(&id) else { continue };
            let name = self.ext_name(&id);
            for (cid, title) in &ui.commands {
                v.commands.push((id.clone(), cid.clone(), format!("{name}: {title}")));
            }
            if ui.button.is_some() || !ui.panel.is_empty() {
                let (title, icon) = ui.button.clone().unwrap_or_else(|| (name.clone(), "puzzle".into()));
                v.entries.push(ExtEntryView {
                    ext: id.clone(),
                    name,
                    title,
                    icon: eve_ui::extbar::icon_of(&icon),
                    panel: ui.panel.into_iter().map(node_view).collect(),
                });
            }
        }
        (!v.entries.is_empty() || !v.commands.is_empty()).then_some(v)
    }

    /// Ctrl(⌘)+Shift+글자를 잡은 확장이 있으면 사건을 보내고 true
    pub(super) fn ext_key(&mut self, c: char) -> bool {
        match self.ext_host.key_owner(c) {
            Some((ext, id)) => {
                self.ext_event(Some(ext), Event::Key(id));
                true
            }
            None => false,
        }
    }

    /// 확장 UI 명령. 처리했으면 true
    pub(super) fn ext_command(&mut self, c: &Command) -> bool {
        match c {
            Command::ToggleExtPanel => {
                self.chrome.ext_panel = !self.chrome.ext_panel;
                self.chrome.ext_open = None;
                if self.chrome.ext_panel
                    && let Some(v) = self.ext_bar()
                    && let [only] = v.entries.as_slice()
                {
                    self.ext_event(Some(only.ext.clone()), Event::Button);
                }
            }
            Command::ExtButton(id) => self.ext_event(Some(id.clone()), Event::Button),
            Command::ExtUi { ext, id, value } => {
                self.ext_event(Some(ext.clone()), Event::Ui { id: id.clone(), value: value.clone() })
            }
            Command::ExtCommand { ext, id } => self.ext_event(Some(ext.clone()), Event::Command(id.clone())),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::VecDeque;

    fn spaces() -> Vec<SpaceTabs> {
        vec![
            ("개인".into(), vec![(1, "https://a.test/".into(), "A".into()), (2, "https://b.test/".into(), "B".into())]),
            ("일".into(), vec![(7, "https://w.test/".into(), "W".into())]),
        ]
    }

    #[test]
    fn world_lists_tabs_of_all_spaces() {
        let w = world_of(&spaces(), 0, Some(2));
        assert_eq!(w.spaces, vec!["개인".to_string(), "일".to_string()]);
        assert_eq!(w.current_space, "개인");
        assert_eq!(w.tabs.len(), 3);
        assert_eq!(w.tabs.iter().filter(|t| t.active).map(|t| t.id).collect::<Vec<_>>(), vec![2]);
        let t7 = w.tabs.iter().find(|t| t.id == 7).unwrap();
        assert_eq!((t7.space.as_str(), t7.url.as_str(), t7.active), ("일", "https://w.test/", false));
    }

    #[test]
    fn requests_map_to_browser_actions() {
        let w = world_of(&spaces(), 0, Some(1));
        let open = |space: Option<&str>| Request::Open {
            url: "https://n.test/".into(),
            background: true,
            space: space.map(str::to_string),
        };
        assert_eq!(
            plan(open(Some("일")), &w),
            Some(Act::Open { url: "https://n.test/".into(), background: true, space: Some(1) })
        );
        assert_eq!(
            plan(open(None), &w),
            Some(Act::Open { url: "https://n.test/".into(), background: true, space: None })
        );
        assert_eq!(plan(open(Some("없음")), &w), None);
        assert_eq!(plan(Request::Close(7), &w), Some(Act::Close(7)));
        assert_eq!(plan(Request::Close(99), &w), None);
        assert_eq!(plan(Request::Activate(7), &w), Some(Act::Activate(7)));
        assert_eq!(plan(Request::Move { tab: 1, space: "일".into() }, &w), Some(Act::Move(1, 1)));
        // 이미 그 공간에 있으면 할 일 없음
        assert_eq!(plan(Request::Move { tab: 7, space: "일".into() }, &w), None);
        assert_eq!(plan(Request::Mute { tab: 2, on: true }, &w), Some(Act::Mute(2, true)));
        assert_eq!(plan(Request::Notify("안녕".into()), &w), Some(Act::Notify("안녕".into())));
        // 주소가 아니면 열지 않는다
        let bad = Request::Open { url: "https://".into(), background: false, space: None };
        assert_eq!(plan(bad, &w), None);
    }

    #[test]
    fn key_codes_map_to_shortcut_chars() {
        use winit::keyboard::KeyCode;
        assert_eq!(key_char(KeyCode::KeyY), Some('Y'));
        assert_eq!(key_char(KeyCode::Digit3), Some('3'));
        assert_eq!(key_char(KeyCode::F5), None);
        assert_eq!(key_char(KeyCode::Numpad3), None);
        assert_eq!(key_char(KeyCode::Escape), None);
    }

    #[test]
    fn pump_stops_when_time_budget_is_spent() {
        let mut q: VecDeque<u32> = (0..10).collect();
        let mut seen = vec![];
        drain_within(
            &mut q,
            |q| q.pop_front(),
            Duration::from_millis(25),
            |_, x| {
                seen.push(x);
                std::thread::sleep(Duration::from_millis(10));
            },
        );
        // 10 ms씩 걸리면 25 ms를 넘긴 뒤 멈춘다 (잠이 길어지는 OS도 있어 개수는 1~3), 나머지는 다음 루프로
        assert!((1..=3).contains(&seen.len()), "{seen:?}");
        assert_eq!(seen, (0..seen.len() as u32).collect::<Vec<_>>());
        assert_eq!(q.len(), 10 - seen.len());
        // 빠르면 최대 64개
        let mut q: VecDeque<u32> = (0..100).collect();
        let mut n = 0;
        drain_within(&mut q, |q| q.pop_front(), Duration::from_millis(25), |_, _| n += 1);
        assert_eq!((n, q.len()), (BATCH, 100 - BATCH));
    }

    #[test]
    fn queue_drains_at_most_64_per_pump() {
        let mut q: VecDeque<u32> = (0..100).collect();
        let mut a = vec![];
        drain_within(&mut q, |q| q.pop_front(), PUMP_BUDGET, |_, x| a.push(x));
        assert_eq!((a.len(), a[0]), (BATCH, 0));
        assert_eq!(q.len(), 100 - BATCH);
        drain_within(&mut q, |q| q.pop_front(), PUMP_BUDGET, |_, _| {});
        assert!(q.is_empty());
    }

    #[test]
    fn storage_file_round_trip_and_garbage() {
        let dir = std::env::temp_dir().join(format!("eve-ext-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = data_path(&dir, "memo-1a2b");
        assert_eq!(read_data(&p), json!({}));
        write_data(&p, &json!({ "n": 1 })).unwrap();
        assert_eq!(read_data(&p), json!({ "n": 1 }));
        std::fs::write(&p, "{깨진").unwrap();
        assert_eq!(read_data(&p), json!({}));
        std::fs::write(&p, "[1,2]").unwrap();
        assert_eq!(read_data(&p), json!({}));
        // 이상한 id도 폴더 밖으로 나가지 않는다
        assert_eq!(data_path(&dir, "../x").parent(), Some(dir.join("ext-data").as_path()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
