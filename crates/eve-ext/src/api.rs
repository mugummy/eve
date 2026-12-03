//! `eve.*` API: 머리말 JS와 네이티브 함수 하나(`__eve_call(name, argsJson) -> resultJson`).
//!
//! 머리말이 `eve` 객체를 만들고 네이티브 함수를 감춘다. 권한·한도 검사는 모두 Rust 쪽 [`State::call`]에서 한다.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::model::{self, ExtUi, ICONS, Request, World, parse_key, parse_nodes, tab_json};

/// 확장마다 저장소 최대 크기 (JSON 글자 수)
pub const MAX_STORAGE: usize = 1 << 20;
/// 분당 탭 열기·알림 최대 횟수
pub const MAX_OPENS_PER_MIN: usize = 10;
pub const MAX_NOTIFIES_PER_MIN: usize = 5;
/// 명령 최대 개수
pub const MAX_COMMANDS: usize = 20;
const MINUTE: Duration = Duration::from_secs(60);

pub const PRELUDE: &str = r#"(() => {
const native = globalThis.__eve_call;
delete globalThis.__eve_call;
const call = (n, ...a) => { const r = native(n, JSON.stringify(a)); return r === undefined ? undefined : JSON.parse(r); };
const L = Object.create(null);
const str = v => String(v);
globalThis.eve = Object.freeze({
  on(name, fn) {
    if (typeof fn !== 'function') throw new TypeError('eve.on: 함수가 필요합니다');
    (L[str(name)] ||= []).push(fn);
  },
  tabs: Object.freeze({
    list: () => call('tabs.list'),
    active: () => call('tabs.active'),
    open: (url, o) => call('tabs.open', str(url), o || {}),
    close: id => call('tabs.close', Number(id)),
    activate: id => call('tabs.activate', Number(id)),
    move: (id, space) => call('tabs.move', Number(id), str(space)),
    mute: (id, on) => call('tabs.mute', Number(id), !!on),
  }),
  spaces: Object.freeze({ list: () => call('spaces.list') }),
  ui: Object.freeze({
    button: o => call('ui.button', o || {}),
    panel: nodes => call('ui.panel', Array.isArray(nodes) ? nodes : []),
  }),
  commands: Object.freeze({ add: (id, title) => call('commands.add', str(id), str(title)) }),
  keys: Object.freeze({ add: (id, combo) => call('keys.add', str(id), str(combo)) }),
  notify: text => call('notify', str(text)),
  alarms: Object.freeze({
    every: (name, minutes) => call('alarms.every', str(name), Number(minutes)),
    once: (name, minutes) => call('alarms.once', str(name), Number(minutes)),
    clear: name => call('alarms.clear', str(name)),
  }),
  storage: Object.freeze({
    get: key => call('storage.get', str(key)),
    set: (key, value) => call('storage.set', str(key), value === undefined ? null : value),
    remove: key => call('storage.remove', str(key)),
  }),
});
globalThis.console = Object.freeze({ log: (...a) => { call('log', a.map(str).join(' ')); } });
globalThis.__eve_dispatch = (name, payload) => {
  const fs = L[name];
  if (!fs) return false;
  const v = JSON.parse(payload);
  for (const f of fs) {
    const r = f(v);
    if (r && typeof r.then === 'function') r.then(undefined, e => call('reject', str(e && e.message || e)));
  }
  return true;
};
})();"#;

/// 예약 하나: 다음 때, 반복 간격
#[derive(Clone, Copy, Debug)]
pub struct Alarm {
    pub next: Instant,
    pub every: Option<Duration>,
}

/// 확장 하나의 Rust 쪽 상태 (JS 함수가 `Rc<RefCell<..>>`로 나눠 쓴다)
pub struct State {
    pub id: String,
    pub name: String,
    pub perms: HashSet<String>,
    pub ui: ExtUi,
    pub data: Map<String, Value>,
    pub data_dirty: bool,
    /// 저장소의 대략 크기 (키 + 값 JSON 글자 수)
    pub data_size: usize,
    pub alarms: HashMap<String, Alarm>,
    pub pending: Vec<Request>,
    pub world: World,
    /// 이번 사건을 처리하는 시각 (예약·속도 제한의 기준)
    pub now: Instant,
    pub opens: VecDeque<Instant>,
    pub notifies: VecDeque<Instant>,
    /// async 핸들러가 실패했다
    pub rejected: Option<String>,
    /// 모든 확장이 나눠 쓰는 단축키 표 (글자 → (확장 id, 단축키 id))
    pub keys: std::rc::Rc<std::cell::RefCell<HashMap<char, (String, String)>>>,
}

/// 저장소 크기 (키 + 값 JSON 글자 수의 합)
pub fn size_of(v: &Value) -> usize {
    v.as_object().map(|m| m.iter().map(|(k, v)| entry_size(k, v)).sum()).unwrap_or(0)
}

fn entry_size(k: &str, v: &Value) -> usize {
    k.len() + serde_json::to_string(v).map(|s| s.len()).unwrap_or(usize::MAX / 4)
}

fn arg(a: &[Value], i: usize) -> &Value {
    a.get(i).unwrap_or(&Value::Null)
}

fn arg_str(a: &[Value], i: usize) -> String {
    model::clip(arg(a, i).as_str().unwrap_or(""))
}

fn arg_u64(a: &[Value], i: usize) -> Result<u64, String> {
    arg(a, i)
        .as_f64()
        .filter(|f| *f >= 0.0 && f.fract() == 0.0)
        .map(|f| f as u64)
        .ok_or("탭 id가 올바르지 않습니다".into())
}

/// 지난 1분 안의 횟수가 한도 아래면 지금을 기록하고 true
fn rate(q: &mut VecDeque<Instant>, now: Instant, max: usize) -> bool {
    while q.front().is_some_and(|t| now.saturating_duration_since(*t) >= MINUTE) {
        q.pop_front();
    }
    if q.len() >= max {
        return false;
    }
    q.push_back(now);
    true
}

impl State {
    fn need(&self, perm: &str) -> Result<(), String> {
        if self.perms.contains(perm) { Ok(()) } else { Err(format!("권한 없음: {perm}")) }
    }

    fn has_tab(&self, id: u64) -> Result<u64, String> {
        if self.world.tabs.iter().any(|t| t.id == id) { Ok(id) } else { Err(format!("없는 탭: {id}")) }
    }

    /// 네이티브 함수 하나. 돌려주는 값은 JSON (None = undefined)
    pub fn call(&mut self, name: &str, a: &[Value]) -> Result<Option<Value>, String> {
        let done = Ok(None);
        match name {
            "tabs.list" => {
                self.need("tabs.read")?;
                Ok(Some(Value::Array(self.world.tabs.iter().map(tab_json).collect())))
            }
            "tabs.active" => {
                self.need("tabs.read")?;
                Ok(Some(self.world.tabs.iter().find(|t| t.active).map(tab_json).unwrap_or(Value::Null)))
            }
            "spaces.list" => {
                self.need("tabs.read")?;
                let cur = &self.world.current_space;
                Ok(Some(Value::Array(
                    self.world.spaces.iter().map(|s| json!({ "name": s, "current": s == cur })).collect(),
                )))
            }
            "tabs.open" => {
                self.need("tabs.write")?;
                let url = arg(a, 0).as_str().unwrap_or("").trim().to_string();
                if !(url.starts_with("https://") || url.starts_with("http://")) {
                    return Err(format!("http(s) 주소만 열 수 있습니다: {}", model::clip(&url)));
                }
                let o = arg(a, 1);
                let space = o.get("space").and_then(Value::as_str).map(str::to_string);
                if let Some(s) = &space
                    && !self.world.spaces.contains(s)
                {
                    return Err(format!("없는 공간: {}", model::clip(s)));
                }
                if !rate(&mut self.opens, self.now, MAX_OPENS_PER_MIN) {
                    return Err("탭을 너무 자주 엽니다 (분당 10번)".into());
                }
                let background = o.get("background").and_then(Value::as_bool).unwrap_or(false);
                self.pending.push(Request::Open { url, background, space });
                done
            }
            "tabs.close" => {
                self.need("tabs.write")?;
                let id = self.has_tab(arg_u64(a, 0)?)?;
                self.pending.push(Request::Close(id));
                done
            }
            "tabs.activate" => {
                self.need("tabs.write")?;
                let id = self.has_tab(arg_u64(a, 0)?)?;
                self.pending.push(Request::Activate(id));
                done
            }
            "tabs.move" => {
                self.need("tabs.write")?;
                let tab = self.has_tab(arg_u64(a, 0)?)?;
                let space = arg_str(a, 1);
                if !self.world.spaces.contains(&space) {
                    return Err(format!("없는 공간: {space}"));
                }
                self.pending.push(Request::Move { tab, space });
                done
            }
            "tabs.mute" => {
                self.need("tabs.write")?;
                let tab = self.has_tab(arg_u64(a, 0)?)?;
                self.pending.push(Request::Mute { tab, on: arg(a, 1).as_bool().unwrap_or(false) });
                done
            }
            "ui.button" => {
                self.need("ui")?;
                let o = arg(a, 0);
                let title = o.get("title").and_then(Value::as_str).map(model::clip).unwrap_or_default();
                let title = if title.trim().is_empty() { self.name.clone() } else { title };
                let icon = o.get("icon").and_then(Value::as_str).filter(|i| ICONS.contains(i)).unwrap_or("puzzle");
                self.ui.button = Some((title, icon.to_string()));
                done
            }
            "ui.panel" => {
                self.need("ui")?;
                self.ui.panel = parse_nodes(arg(a, 0));
                done
            }
            "commands.add" => {
                self.need("ui")?;
                let (id, title) = (arg_str(a, 0), arg_str(a, 1));
                if id.is_empty() || title.trim().is_empty() {
                    return Err("명령 id와 이름이 필요합니다".into());
                }
                if self.ui.commands.iter().any(|(i, _)| *i == id) {
                    return Err(format!("이미 있는 명령: {id}"));
                }
                if self.ui.commands.len() >= MAX_COMMANDS {
                    return Err("명령이 너무 많습니다 (최대 20개)".into());
                }
                self.ui.commands.push((id, title));
                done
            }
            "keys.add" => {
                self.need("keys")?;
                let id = arg_str(a, 0);
                let c = parse_key(&arg_str(a, 1))?;
                let mut keys = self.keys.borrow_mut();
                if let Some((owner, _)) = keys.get(&c) {
                    return Err(format!("이미 쓰는 단축키입니다 ({owner}): Ctrl+Shift+{c}"));
                }
                keys.insert(c, (self.id.clone(), id.clone()));
                self.ui.keys.push((id, c));
                done
            }
            "notify" => {
                self.need("notify")?;
                if !rate(&mut self.notifies, self.now, MAX_NOTIFIES_PER_MIN) {
                    return Err("알림이 너무 잦습니다 (분당 5번)".into());
                }
                self.pending.push(Request::Notify(arg_str(a, 0)));
                done
            }
            "alarms.every" | "alarms.once" => {
                self.need("alarms")?;
                let name_ = arg_str(a, 0);
                let mins = arg(a, 1).as_f64().filter(|m| m.is_finite()).unwrap_or(1.0).clamp(1.0, 60.0 * 24.0 * 7.0);
                let d = Duration::from_secs_f64(mins * 60.0);
                let every = (name == "alarms.every").then_some(d);
                self.alarms.insert(name_, Alarm { next: self.now + d, every });
                done
            }
            "alarms.clear" => {
                self.need("alarms")?;
                self.alarms.remove(&arg_str(a, 0));
                done
            }
            "storage.get" => {
                self.need("storage")?;
                Ok(Some(self.data.get(&arg_str(a, 0)).cloned().unwrap_or(Value::Null)))
            }
            "storage.set" => {
                self.need("storage")?;
                let key = arg_str(a, 0);
                let v = arg(a, 1).clone();
                let old = self.data.get(&key).map(|o| entry_size(&key, o)).unwrap_or(0);
                let size = self.data_size.saturating_sub(old) + entry_size(&key, &v);
                if size > MAX_STORAGE {
                    return Err("저장소가 1 MB를 넘습니다".into());
                }
                self.data.insert(key, v);
                self.data_size = size;
                self.data_dirty = true;
                done
            }
            "storage.remove" => {
                self.need("storage")?;
                let key = arg_str(a, 0);
                if let Some(o) = self.data.remove(&key) {
                    self.data_size = self.data_size.saturating_sub(entry_size(&key, &o));
                    self.data_dirty = true;
                }
                done
            }
            "log" => {
                if std::env::var_os("EVE_EXT_LOG").is_some() {
                    eprintln!("[확장 {}] {}", self.id, arg_str(a, 0));
                }
                done
            }
            "reject" => {
                self.rejected.get_or_insert(arg_str(a, 0));
                done
            }
            _ => Err(format!("모르는 API: {name}")),
        }
    }
}
