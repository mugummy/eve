//! 확장과 앱이 주고받는 값: 사건·지금 상태·요청·패널 노드·권한·단축키.

use serde_json::{Value, json};

/// 확장 하나 (앱이 `extensions.json`에서 만들어 준다)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub id: String,
    pub name: String,
    /// 브라우저 코드 (QuickJS에서 돈다)
    pub code: String,
    /// 선언한 권한 ([`PERMS`]의 이름)
    pub perms: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabInfo {
    pub id: u64,
    pub url: String,
    pub title: String,
    /// 공간 이름
    pub space: String,
    pub active: bool,
}

/// 지금 브라우저 상태 (사건을 보낼 때마다 앱이 새로 만든다)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct World {
    pub tabs: Vec<TabInfo>,
    pub spaces: Vec<String>,
    pub current_space: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Start,
    TabCreated(TabInfo),
    TabUpdated(TabInfo),
    TabClosed(u64),
    /// 확장 버튼을 눌렀다
    Button,
    Command(String),
    Key(String),
    Ui {
        id: String,
        value: Option<String>,
    },
    Alarm(String),
}

impl Event {
    /// JS 사건 이름
    pub fn name(&self) -> &'static str {
        match self {
            Event::Start => "start",
            Event::TabCreated(_) => "tabCreated",
            Event::TabUpdated(_) => "tabUpdated",
            Event::TabClosed(_) => "tabClosed",
            Event::Button => "button",
            Event::Command(_) => "command",
            Event::Key(_) => "key",
            Event::Ui { .. } => "ui",
            Event::Alarm(_) => "alarm",
        }
    }

    /// 듣는 함수에 넘길 값
    pub fn payload(&self) -> Value {
        match self {
            Event::Start | Event::Button => json!({}),
            Event::TabCreated(t) | Event::TabUpdated(t) => tab_json(t),
            Event::TabClosed(id) => json!({ "id": id }),
            Event::Command(id) | Event::Key(id) => json!({ "id": id }),
            Event::Ui { id, value } => json!({ "id": id, "value": value }),
            Event::Alarm(name) => json!({ "name": name }),
        }
    }
}

pub(crate) fn tab_json(t: &TabInfo) -> Value {
    json!({ "id": t.id, "url": t.url, "title": t.title, "space": t.space, "active": t.active })
}

/// 확장이 앱에 바라는 일
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Open { url: String, background: bool, space: Option<String> },
    Close(u64),
    Activate(u64),
    Move { tab: u64, space: String },
    Mute { tab: u64, on: bool },
    Notify(String),
}

/// 확장 패널의 한 줄 (Eve 디자인 부품으로 그린다)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Text(String),
    Button { id: String, label: String },
    Toggle { id: String, label: String, on: bool },
    Input { id: String, placeholder: String, value: String },
    Item { id: String, label: String, detail: String },
}

/// 확장이 선언한 화면 요소
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtUi {
    /// (이름, 아이콘 이름)
    pub button: Option<(String, String)>,
    pub panel: Vec<Node>,
    /// (명령 id, 이름)
    pub commands: Vec<(String, String)>,
    /// (단축키 id, Ctrl+Shift+글자)
    pub keys: Vec<(String, char)>,
}

impl ExtUi {
    pub fn is_empty(&self) -> bool {
        self.button.is_none() && self.panel.is_empty() && self.commands.is_empty() && self.keys.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Caution,
}

/// 확장이 선언할 수 있는 권한 (이름, 설치 화면 설명, 수준)
pub const PERMS: &[(&str, &str, Level)] = &[
    ("tabs.read", "열린 탭의 주소와 제목을 읽음", Level::Caution),
    ("tabs.write", "탭을 열고 닫고 옮김", Level::Caution),
    ("ui", "버튼·패널·팔레트 명령", Level::Info),
    ("keys", "단축키", Level::Info),
    ("notify", "알림 표시", Level::Info),
    ("alarms", "예약 실행", Level::Info),
    ("storage", "자기 설정 저장", Level::Info),
];

pub fn perm_known(name: &str) -> bool {
    PERMS.iter().any(|(n, _, _)| *n == name)
}

/// 패널 아이콘 이름 (모르는 이름은 puzzle)
pub const ICONS: &[&str] = &["puzzle", "star", "bolt", "list", "clock", "note", "tabs", "moon", "search"];

/// 브라우저가 쓰는 Ctrl+Shift 글자 (확장이 잡을 수 없다)
pub const RESERVED_KEYS: &[char] = &['D', 'F', 'J', 'K', 'L', 'R', 'T', 'W'];

/// `"Ctrl+Shift+Y"` → `'Y'`. 허용: Ctrl(또는 Cmd)+Shift+A–Z·0–9, 브라우저 키 제외
pub fn parse_key(combo: &str) -> Result<char, String> {
    let parts: Vec<String> = combo.split('+').map(|p| p.trim().to_ascii_lowercase()).collect();
    let bad = || format!("단축키는 Ctrl+Shift+글자만 됩니다: {combo}");
    if parts.len() != 3 {
        return Err(bad());
    }
    let has = |n: &[&str]| parts[..2].iter().any(|p| n.contains(&p.as_str()));
    if !has(&["ctrl", "cmd", "control", "command"]) || !has(&["shift"]) {
        return Err(bad());
    }
    let k = &parts[2];
    let mut cs = k.chars();
    let (Some(c), None) = (cs.next(), cs.next()) else { return Err(bad()) };
    let c = c.to_ascii_uppercase();
    if !c.is_ascii_alphanumeric() {
        return Err(bad());
    }
    if RESERVED_KEYS.contains(&c) {
        return Err(format!("브라우저가 쓰는 단축키입니다: Ctrl+Shift+{c}"));
    }
    Ok(c)
}

/// 패널 노드 최대 개수·글 길이
pub const MAX_NODES: usize = 50;
pub const MAX_TEXT: usize = 200;

pub(crate) fn clip(s: &str) -> String {
    s.chars().take(MAX_TEXT).collect()
}

/// JSON 배열 → 노드 (모르는 모양은 건너뛰고, 개수와 글 길이를 자른다)
pub fn parse_nodes(v: &Value) -> Vec<Node> {
    let Some(a) = v.as_array() else { return vec![] };
    let s = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).map(clip);
    a.iter()
        .filter_map(|o| {
            let str_of = |k: &str| s(o, k).unwrap_or_default();
            if let Some(id) = s(o, "button") {
                Some(Node::Button { id, label: str_of("label") })
            } else if let Some(id) = s(o, "toggle") {
                Some(Node::Toggle {
                    id,
                    label: str_of("label"),
                    on: o.get("on").and_then(Value::as_bool).unwrap_or(false),
                })
            } else if let Some(id) = s(o, "input") {
                Some(Node::Input { id, placeholder: str_of("placeholder"), value: str_of("value") })
            } else if let Some(id) = s(o, "item") {
                Some(Node::Item { id, label: str_of("label"), detail: str_of("detail") })
            } else {
                s(o, "text").map(Node::Text)
            }
        })
        .take(MAX_NODES)
        .collect()
}

/// AI에게 주는 API 설명 (`docs/extensions.md`와 같은 내용)
pub const API_DOC: &str = "\
Browser code (field `background`) runs in a small sandboxed JavaScript engine inside Eve, not in any page. \
It has no DOM, no fetch, no network, no cookies, no passwords and no history: only the `eve` object below. \
Declare in `perms` exactly the permissions the code uses; calling an API without its permission throws.

Events: eve.on(name, fn) where name is one of
  'start' (once, when the extension loads: declare buttons, panels, commands, keys, alarms here),
  'tabCreated' (tab), 'tabUpdated' (tab, after a page finished loading), 'tabClosed' ({id}) (these three need tabs.read),
  'button' (the user opened this extension in the extensions menu), 'command' ({id}), 'key' ({id}),
  'ui' ({id, value}: a panel control was used; toggles send 'true'/'false', inputs send their text on Enter),
  'alarm' ({name}).
A tab is {id, url, title, space, active}. Handlers may be async.

APIs (permission in brackets):
  eve.tabs.list() -> tabs of all spaces, eve.tabs.active() -> tab or null, eve.spaces.list() -> [{name, current}] [tabs.read]
  eve.tabs.open(url, {background, space}), eve.tabs.close(id), eve.tabs.activate(id), eve.tabs.move(id, spaceName),
  eve.tabs.mute(id, on) [tabs.write] (at most 10 opens per minute)
  eve.ui.button({title, icon}) with icon one of puzzle star bolt list clock note tabs moon search;
  eve.ui.panel(nodes) replaces the panel shown under the button; nodes are {text}, {button:id, label},
  {toggle:id, label, on}, {input:id, placeholder, value}, {item:id, label, detail} (max 50, text max 200 chars);
  eve.commands.add(id, title) adds a command palette entry [ui]
  eve.keys.add(id, 'Ctrl+Shift+<letter or digit>') (not D F J K L R T W) [keys]
  eve.notify(text) shows a short notice (at most 5 per minute) [notify]
  eve.alarms.every(name, minutes), eve.alarms.once(name, minutes), eve.alarms.clear(name) (minimum 1 minute) [alarms]
  eve.storage.get(key), eve.storage.set(key, jsonValue), eve.storage.remove(key) (max 1 MB in total) [storage]
  console.log(...) for debugging.
Each event must finish within 50 ms and the extension may use at most 8 MB of memory; \
an extension that fails 3 times in a row is turned off. Keep state small and call eve.ui.panel again after it changes.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_parse() {
        assert_eq!(parse_key("Ctrl+Shift+Y"), Ok('Y'));
        assert_eq!(parse_key("shift + cmd + 3"), Ok('3'));
        assert!(parse_key("Ctrl+Shift+T").is_err());
        assert!(parse_key("Ctrl+Y").is_err());
        assert!(parse_key("Ctrl+Shift+F5").is_err());
        assert!(parse_key("Alt+Shift+Y").is_err());
    }
}
