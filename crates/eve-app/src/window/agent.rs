//! AI 패널의 뒤편: 대화 기록, 요청 스레드, 브라우저 도구 실행, 확인, 확장 만들기·설치.
//!
//! 흐름 (한 번의 질문)
//! 1. 사용자 말 → 기록에 넣고 요청 스레드를 띄운다 (`eve_ai::chat`, 스트리밍)
//! 2. 글 조각이 오는 대로 패널에 붙인다
//! 3. 답이 도구를 부르면 하나씩 실행한다. 페이지 도구는 `agent.js`를 넣어 실행하고 결과(JSON 글)를 기다린다.
//!    누르기·입력은 먼저 요소를 확인(`describe`)하고, 위험하면 패널에 확인 카드를 띄워 기다린다
//! 4. 결과를 모두 모으면 기록에 넣고 다시 요청 (최대 [`MAX_STEPS`]번)

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use eve_ai::agent::{self, Element};
use eve_ai::ext::{self, Extension};
use eve_ai::perm::{self, Act, Decision, Permissions, Policy};
use eve_ai::{AiError, Block, Config, Event, Kind, Message, Reply, Role, Stop, Value};
use eve_engine::Engine;
use eve_ui::{
    AiChoice, AiSetup, AiTab, AiView, ChatItem, ConfirmView, ExtDraft, ExtView, PermLevel, PermRow, ToolState,
};
use url::Url;

use super::Browser;

const AGENT_JS: &str = include_str!("../agent.js");
/// 한 질문에서 모델에게 다시 묻는 최대 횟수 (도구를 끝없이 부르지 않게)
const MAX_STEPS: u32 = 30;
/// 페이지 스크립트를 기다리는 최대 시간
const JS_TIMEOUT: Duration = Duration::from_secs(15);
/// 페이지를 다 불러오기를 기다리는 최대 시간
const LOAD_WAIT: Duration = Duration::from_secs(12);

pub(super) enum JobMsg {
    Event(Event),
    Done(Result<Reply, AiError>),
}

pub(super) struct Job {
    pub(super) rx: Receiver<JobMsg>,
    pub(super) cancel: Arc<AtomicBool>,
}

pub(crate) type Slot = Rc<RefCell<Option<Result<String, String>>>>;

#[derive(PartialEq, Eq)]
enum Phase {
    /// 페이지를 다 불러오길 기다린 뒤 스크립트를 실행한다
    Load,
    /// 요소 정보를 기다린다 (누르기·입력)
    Describe,
    /// 결과를 기다린다
    Act,
}

struct Call {
    id: String,
    name: String,
    input: Value,
    /// 패널의 줄 번호
    item: usize,
    el: Option<Element>,
    /// 확인을 물을 때의 판단 (무엇 때문에 묻는지)
    decision: Option<Decision>,
}

struct Running {
    call: Call,
    phase: Phase,
    slot: Slot,
    since: Instant,
}

/// 패널·에이전트 상태
pub(super) struct Ai {
    pub cfg: Config,
    pub(super) items: Vec<ChatItem>,
    history: Vec<Message>,
    job: Option<Job>,
    queue: VecDeque<Call>,
    results: Vec<Block>,
    running: Option<Running>,
    confirm: Option<Call>,
    steps: u32,
    /// AI 권한 (설정에 저장)
    pub perms: Permissions,
    /// 이 대화 동안 묻지 않기로 한 종류 (새 대화면 비운다)
    session: HashSet<Act>,
    pub(super) draft: Option<(Extension, ExtDraft)>,
    ext_job: Option<Job>,
    ext_request: String,
    pub(super) ext_error: Option<String>,
    rev: u64,
    /// 만든 확장을 넣을 파일
    ext_path: Option<std::path::PathBuf>,
    /// AI 테마 만들기
    theme_job: Option<Job>,
    pub(super) theme_state: eve_ui::AiThemeState,
    /// 미리 보는 동안 원래 모양 (공간 번호, 모양). "되돌리기"면 이것으로, "적용"이면 버린다
    pub(super) theme_backup: Option<(usize, crate::look::Src)>,
}

impl Ai {
    pub fn new(cfg: Config, perms: Permissions, dir: Option<&std::path::Path>) -> Ai {
        Ai {
            cfg,
            items: Vec::new(),
            history: Vec::new(),
            job: None,
            queue: VecDeque::new(),
            results: Vec::new(),
            running: None,
            confirm: None,
            steps: 0,
            perms,
            session: HashSet::new(),
            draft: None,
            ext_job: None,
            ext_request: String::new(),
            ext_error: None,
            rev: 0,
            ext_path: dir.map(|d| d.join("extensions.json")),
            theme_job: None,
            theme_state: eve_ui::AiThemeState::Idle,
            theme_backup: None,
        }
    }

    /// 확장 목록을 파일에서 읽는다
    pub fn load_extensions(&self) -> Vec<Extension> {
        self.ext_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| ext::load_all(&t))
            .unwrap_or_default()
    }

    fn busy(&self) -> bool {
        self.job.is_some() || self.running.is_some() || self.confirm.is_some() || !self.queue.is_empty()
    }

    fn secret_name(kind: Kind) -> String {
        format!("ai/{}", kind.key())
    }

    fn notice(&mut self, text: impl Into<String>, error: bool) {
        self.items.push(ChatItem::Notice { text: text.into(), error });
    }

    /// 대화가 사용자 차례로 끝나 있으면 정리한다 (다음 질문이 올바른 순서로 이어지도록)
    fn close_turn(&mut self) {
        match self.history.last() {
            Some(m) if m.role == Role::User => {
                if m.blocks.iter().any(|b| matches!(b, Block::ToolResult { .. })) {
                    self.history.push(Message {
                        role: Role::Assistant,
                        blocks: vec![Block::Text("(중단됨)".into())],
                        raw: None,
                    });
                } else {
                    self.history.pop();
                }
            }
            _ => {}
        }
    }

    fn set_tool(&mut self, item: usize, text: Option<String>, state: ToolState) {
        if let Some(ChatItem::Tool { text: t, state: s }) = self.items.get_mut(item) {
            if let Some(x) = text {
                *t = x;
            }
            *s = state;
        }
    }
}

pub(super) fn spawn_chat(
    cfg: Config,
    key: Option<String>,
    system: &'static str,
    tools: Vec<eve_ai::Tool>,
    history: Vec<Message>,
    repaint: egui::Context,
) -> Job {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    std::thread::Builder::new()
        .name("eve-ai".into())
        .spawn(move || {
            let r = eve_ai::chat(&cfg, key.as_deref(), system, &tools, &history, c2, |ev| {
                let _ = tx.send(JobMsg::Event(ev));
                repaint.request_repaint();
            });
            let _ = tx.send(JobMsg::Done(r));
            repaint.request_repaint();
        })
        .ok();
    Job { rx, cancel }
}

/// 페이지 스크립트 결과를 기다리는 자리. 결과는 `fill_slot`이 넣는다 (`Reply::Slot`)
pub(super) fn js_slot(
    pages: &mut super::Pages<eve_engine::cef_backend::CefEngine, super::Reply>,
    tab: u64,
    js: &str,
) -> Slot {
    let slot: Slot = Rc::default();
    if !pages.eval(tab, js, super::Reply::Slot(slot.clone())) {
        *slot.borrow_mut() = Some(Err("탭이 닫혔습니다".into()));
    }
    slot
}

/// 스크립트 결과(JSON 값)를 글자로 넣는다
pub(crate) fn fill_slot(slot: &Slot, value: Result<Value, String>) {
    *slot.borrow_mut() = Some(match value {
        Ok(Value::String(s)) => Ok(s),
        Ok(Value::Null) => Ok(String::new()),
        Ok(v) => Ok(v.to_string()),
        Err(e) => Err(e),
    });
}

fn level(l: ext::Level) -> PermLevel {
    match l {
        ext::Level::Info => PermLevel::Info,
        ext::Level::Caution => PermLevel::Caution,
        ext::Level::Danger => PermLevel::Danger,
    }
}

fn model_label(cfg: &Config) -> String {
    match cfg.kind {
        Kind::Claude => {
            let m = match cfg.model.as_str() {
                "claude-opus-5-5" => "Claude Opus 5.5".to_string(),
                "claude-sonnet-5-5" => "Claude Sonnet 5.5".to_string(),
                "claude-haiku-5-5" => "Claude Haiku 5.5".to_string(),
                other => other.to_string(),
            };
            let e = match cfg.effort.as_str() {
                "low" => " · 빠르게",
                "high" => " · 깊게",
                _ => "",
            };
            format!("{m}{e}")
        }
        Kind::OpenAi => {
            let host = cfg.base_url.split("://").nth(1).unwrap_or(&cfg.base_url).split('/').next().unwrap_or("");
            let local = host.starts_with("localhost") || host.starts_with("127.");
            format!("{} · {}", cfg.model, if local { "로컬" } else { host })
        }
    }
}

impl Browser {
    pub(super) fn ai_key(&self) -> Option<String> {
        self.vault.as_ref().and_then(|v| v.secret(&Ai::secret_name(self.ai.cfg.kind))).map(str::to_string)
    }

    pub(super) fn ai_configured(&self) -> bool {
        self.ai_key().is_some() || self.ai.cfg.key_optional()
    }

    /// 패널에 그릴 것 (목록처럼 빌려 오는 것은 부른 쪽이 필드에서 직접 채운다: 다른 필드를 동시에 바꿀 수 있게)
    pub(super) fn ai_view_base(&self) -> AiView<'static> {
        AiView {
            configured: self.ai_configured(),
            provider: model_label(&self.ai.cfg),
            setup: AiSetup {
                kind: self.ai.cfg.kind.key().into(),
                model: self.ai.cfg.model.clone(),
                base_url: self.ai.cfg.base_url.clone(),
                effort: self.ai.cfg.effort.clone(),
                key: String::new(),
            },
            has_key: self.ai_key().is_some(),
            items: &[],
            busy: self.ai.busy(),
            confirm: self.ai_confirm_text(),
            perms: &[],
            blocked_sites: &[],
            mask: self.ai.perms.mask_private,
            host: self.tabs.get(self.active).map(|t| eve_shield::host_of(&t.url)).unwrap_or_default(),
            extensions: &[],
            draft: None,
            making: self.ai.ext_job.is_some(),
            ext_error: None,
        }
    }

    /// 권한 설정 줄 (패널용)
    pub(super) fn perm_rows(&self) -> Vec<PermRow> {
        Act::ALL
            .iter()
            .map(|a| PermRow {
                key: a.key(),
                label: a.label(),
                detail: a.detail(),
                policy: match self.ai.perms.policy(*a) {
                    Policy::Allow => 0,
                    Policy::Ask => 1,
                    Policy::Block => 2,
                },
                sensitive: a.sensitive(),
            })
            .collect()
    }

    /// 확장 목록 (패널용)
    pub(super) fn ext_views(&self) -> Vec<ExtView> {
        self.exts
            .iter()
            .map(|e| {
                let hosts: Vec<String> = e
                    .matches
                    .iter()
                    .map(|m| {
                        if m == "<all_urls>" || m.starts_with("*://*/") {
                            "모든 사이트".to_string()
                        } else {
                            m.split("://")
                                .nth(1)
                                .unwrap_or(m)
                                .split('/')
                                .next()
                                .unwrap_or("")
                                .trim_start_matches("*.")
                                .to_string()
                        }
                    })
                    .collect();
                ExtView {
                    name: e.name.clone(),
                    description: e.description.clone(),
                    sites: hosts.join(", "),
                    enabled: e.enabled,
                }
            })
            .collect()
    }

    /// 매 프레임: 요청 결과를 받고, 도구를 진행한다
    pub(super) fn ai_tick(&mut self) {
        self.ai_poll_job();
        self.ai_poll_ext();
        self.ai_poll_theme();
        self.ai_advance();
    }

    fn ai_poll_job(&mut self) {
        let Some(job) = &self.ai.job else { return };
        let mut done = None;
        let mut texts = Vec::new();
        while let Ok(m) = job.rx.try_recv() {
            match m {
                JobMsg::Event(Event::Text(t)) => texts.push(t),
                JobMsg::Event(Event::ToolStart(_)) => {}
                JobMsg::Done(r) => done = Some(r),
            }
        }
        for t in texts {
            match self.ai.items.last_mut() {
                Some(ChatItem::Assistant(s)) => s.push_str(&t),
                _ => self.ai.items.push(ChatItem::Assistant(t)),
            }
        }
        let Some(r) = done else { return };
        self.ai.job = None;
        match r {
            Ok(reply) => self.ai_on_reply(reply),
            Err(AiError::Cancelled) => {
                self.ai.notice("멈췄습니다", false);
                self.ai.close_turn();
            }
            Err(e) => {
                self.ai.notice(e.to_string(), true);
                self.ai.close_turn();
            }
        }
    }

    fn ai_on_reply(&mut self, reply: Reply) {
        if let Stop::Refusal(why) = &reply.stop {
            if matches!(self.ai.items.last(), Some(ChatItem::Assistant(_))) {
                self.ai.items.pop();
            }
            let detail = why.as_deref().map(|w| format!(" ({w})")).unwrap_or_default();
            self.ai.notice(format!("AI가 이 요청에는 답하지 않았습니다{detail}. 다르게 물어봐 주세요."), true);
            self.ai.close_turn();
            return;
        }
        let mut msg = reply.message;
        let empty = msg.blocks.is_empty() && msg.raw.as_ref().is_none_or(|r| r.is_empty());
        if empty {
            msg = Message { role: Role::Assistant, blocks: vec![Block::Text("(빈 답)".into())], raw: None };
        }
        let calls: Vec<(String, String, Value)> =
            msg.tool_uses().map(|(id, name, input)| (id.to_string(), name.to_string(), input.clone())).collect();
        self.ai.history.push(msg);
        if reply.stop == Stop::MaxTokens {
            self.ai.notice("답이 너무 길어 중간에 잘렸습니다", false);
        }
        if calls.is_empty() {
            return;
        }
        self.ai.steps += 1;
        let over = self.ai.steps > MAX_STEPS;
        for (id, name, input) in calls {
            let el = None;
            let text = agent::describe_call(&name, &input, el.as_ref());
            if over {
                self.ai.results.push(Block::ToolResult {
                    id,
                    content: "단계 제한에 걸려 실행하지 않았습니다. 지금까지 한 일을 사용자에게 알려 주세요.".into(),
                    is_error: true,
                });
                continue;
            }
            self.ai.items.push(ChatItem::Tool { text, state: ToolState::Running });
            let item = self.ai.items.len() - 1;
            self.ai.queue.push_back(Call { id, name, input, item, el, decision: None });
        }
        if over {
            self.ai.notice(format!("한 번에 {MAX_STEPS}단계까지만 진행합니다. 이어서 하려면 다시 말해 주세요."), false);
        }
    }

    /// 도구를 하나씩 진행하고, 다 끝나면 결과를 보내 다시 묻는다
    fn ai_advance(&mut self) {
        loop {
            if self.ai.running.is_some() {
                if !self.ai_poll_running() {
                    return;
                }
                continue;
            }
            if self.ai.confirm.is_some() {
                return;
            }
            if let Some(call) = self.ai.queue.pop_front() {
                self.ai_start_call(call);
                continue;
            }
            break;
        }
        if !self.ai.results.is_empty() && self.ai.job.is_none() {
            let results = std::mem::take(&mut self.ai.results);
            self.ai.history.push(Message::tool_results(results));
            if self.ai.steps > MAX_STEPS {
                self.ai.close_turn();
                return;
            }
            self.ai_request();
        }
    }

    fn ai_finish(&mut self, call: Call, result: Result<String, String>) {
        let (content, is_error) = match result {
            Ok(s) => (s, false),
            Err(e) => (e, true),
        };
        let state = if is_error { ToolState::Failed } else { ToolState::Done };
        self.ai.set_tool(call.item, None, state);
        self.ai.results.push(Block::ToolResult { id: call.id, content, is_error });
    }

    fn ai_start_call(&mut self, call: Call) {
        if let Err(e) = agent::validate(&call.name, &call.input) {
            self.ai_finish(call, Err(e));
            return;
        }
        // AI를 쓰지 않을 사이트: 그 사이트를 읽거나 조작하거나 그리로 가지 않는다
        if let Some(host) = self.ai_blocked_target(&call) {
            self.ai.set_tool(call.item, None, ToolState::Blocked);
            self.ai.results.push(Block::ToolResult {
                id: call.id,
                content: format!(
                    "사용자가 {host} 에서는 AI를 쓰지 않도록 설정했습니다. 이 사이트를 읽거나 조작하지 말고, 사용자에게 직접 하도록 안내하세요."
                ),
                is_error: true,
            });
            return;
        }
        match call.name.as_str() {
            // 누르기·입력은 먼저 요소를 확인한 뒤(`describe`) 권한을 따진다
            "click" | "type_text" => {
                if self.ai_page_missing(&call) {
                    let msg = "지금 탭은 새 탭(빈 페이지)입니다. navigate로 주소를 여세요";
                    self.ai_finish(call, Err(msg.into()));
                    return;
                }
                self.ai.running =
                    Some(Running { call, phase: Phase::Load, slot: Rc::default(), since: Instant::now() });
            }
            _ => self.ai_gate(call),
        }
    }

    fn ai_page_missing(&self, _call: &Call) -> bool {
        self.tabs.get(self.active).is_none_or(|t| t.is_blank()) || self.active_page().is_none()
    }

    /// 이 호출이 AI 금지 사이트를 건드리면 그 호스트
    fn ai_blocked_target(&self, call: &Call) -> Option<String> {
        let perms = &self.ai.perms;
        let url = match call.name.as_str() {
            "navigate" | "open_tab" => {
                let raw = call.input.get("url").and_then(Value::as_str).unwrap_or("");
                agent::normalize_url(raw).ok()?
            }
            "read_page" | "scroll" | "click" | "type_text" => self.tabs.get(self.active)?.url.clone(),
            "switch_tab" => {
                let i = call.input.get("index").and_then(Value::as_i64).unwrap_or(-1);
                self.tabs.get(usize::try_from(i).ok()?)?.url.clone()
            }
            _ => return None,
        };
        perms
            .site_blocked(&url)
            .then(|| url.split("://").nth(1).unwrap_or(&url).split('/').next().unwrap_or("").to_string())
    }

    /// 권한 확인: 허용이면 실행, 묻기면 확인 카드, 막기면 거절 결과
    fn ai_gate(&mut self, mut call: Call) {
        let acts = perm::classify(&call.name, &call.input, call.el.as_ref());
        let d = perm::decide(&self.ai.perms, &acts, &self.ai.session);
        match d.policy {
            Policy::Allow => self.ai_execute(call),
            Policy::Ask => {
                call.decision = Some(d);
                self.ai.confirm = Some(call);
                self.window.request_redraw();
            }
            Policy::Block => {
                self.ai.set_tool(call.item, None, ToolState::Blocked);
                self.ai.results.push(Block::ToolResult {
                    id: call.id,
                    content: format!(
                        "사용자의 AI 권한 설정에서 '{}'(을)를 막아 두어 실행하지 않았습니다. 다른 방법으로 우회하지 말고, 사용자에게 직접 하거나 설정을 바꾸도록 안내하세요.",
                        d.labels()
                    ),
                    is_error: true,
                });
            }
        }
    }

    /// 실제로 실행한다 (권한 확인을 통과한 뒤)
    fn ai_execute(&mut self, call: Call) {
        let input = call.input.clone();
        let int = |k: &str| input.get(k).and_then(Value::as_i64).unwrap_or(-1);
        let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        match call.name.as_str() {
            "list_tabs" => {
                let list: Vec<String> = self
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        let here = if i == self.active { " (지금 탭)" } else { "" };
                        let url = if self.ai.perms.site_blocked(&t.url) { "(AI 금지 사이트)" } else { &t.url };
                        format!("{i}: {} — {url}{here}", if t.title.is_empty() { "(제목 없음)" } else { &t.title })
                    })
                    .collect();
                self.ai_finish(call, Ok(list.join("\n")));
            }
            "switch_tab" => {
                let i = int("index");
                if i >= 0 && (i as usize) < self.tabs.len() {
                    self.activate(i as usize);
                    self.ai_finish(call, Ok(format!("탭 {i}로 갔습니다")));
                } else {
                    self.ai_finish(call, Err(format!("탭 {i}이 없습니다. list_tabs로 확인하세요")));
                }
            }
            "open_tab" | "navigate" => {
                match agent::normalize_url(&s("url")).and_then(|u| Url::parse(&u).map_err(|e| e.to_string())) {
                    Ok(url) => {
                        if call.name == "open_tab" {
                            self.new_tab(url.clone());
                        } else if let Some(p) = self.active_page() {
                            self.pages.engine.load(p, url.as_str());
                        } else {
                            self.new_tab(url.clone());
                        }
                        self.ai_finish(call, Ok(format!("{url} 을(를) 여는 중입니다. 내용은 read_page로 읽으세요")));
                    }
                    Err(e) => self.ai_finish(call, Err(e)),
                }
            }
            "go_back" => match (self.active_page(), self.tabs.get(self.active).map(|t| t.id)) {
                (Some(p), Some(tab)) if self.pages.state(tab).is_some_and(|s| s.can_back) => {
                    self.pages.engine.back(p);
                    self.ai_finish(call, Ok("뒤로 갔습니다".into()));
                }
                _ => self.ai_finish(call, Err("뒤로 갈 페이지가 없습니다".into())),
            },
            "close_tab" => {
                let i = int("index");
                if i < 0 || i as usize >= self.tabs.len() {
                    self.ai_finish(call, Err(format!("탭 {i}이 없습니다")));
                } else if self.tabs.len() == 1 {
                    self.ai_finish(call, Err("마지막 탭은 닫을 수 없습니다".into()));
                } else {
                    let _ = self.close_tab(i as usize);
                    self.ai_finish(call, Ok(format!("탭 {i}을 닫았습니다")));
                }
            }
            "read_page" | "scroll" => {
                if self.ai_page_missing(&call) {
                    let msg = "지금 탭은 새 탭(빈 페이지)입니다. navigate로 주소를 여세요";
                    let r = if call.name == "read_page" { Ok(msg.to_string()) } else { Err(msg.to_string()) };
                    self.ai_finish(call, r);
                    return;
                }
                self.ai.running =
                    Some(Running { call, phase: Phase::Load, slot: Rc::default(), since: Instant::now() });
            }
            "click" | "type_text" => match self.active_page() {
                Some(_) => self.ai_act(call),
                None => self.ai_finish(call, Err("탭이 닫혔습니다".into())),
            },
            other => {
                let msg = format!("알 수 없는 도구: {other}");
                self.ai_finish(call, Err(msg));
            }
        }
    }

    /// 실행 중인 도구를 살핀다. 끝났으면 true (다음 것으로)
    fn ai_poll_running(&mut self) -> bool {
        if self.ai.running.is_none() {
            return true;
        }
        let tab = self.tabs.get(self.active).filter(|t| t.page.is_some()).map(|t| t.id);
        let Some(tab) = tab else {
            let r = self.ai.running.take().expect("위에서 확인");
            self.ai_finish(r.call, Err("탭이 닫혔습니다".into()));
            return true;
        };
        let loading = self.pages.state(tab).is_some_and(|s| s.loading);
        let Some(run) = self.ai.running.as_mut() else { return true };
        match run.phase {
            Phase::Load => {
                if loading && run.since.elapsed() < LOAD_WAIT {
                    self.egui_ctx.request_repaint_after(Duration::from_millis(150));
                    return false;
                }
                let i = run.call.input.get("index").and_then(Value::as_i64).unwrap_or(-1);
                let (js, phase) = match run.call.name.as_str() {
                    "read_page" => (format!("{AGENT_JS}\n__eveAgent.read()"), Phase::Act),
                    "scroll" => {
                        let d = run.call.input.get("direction").and_then(Value::as_str).unwrap_or("down");
                        (format!("{AGENT_JS}\n__eveAgent.scroll({})", serde_json(d)), Phase::Act)
                    }
                    _ => (format!("{AGENT_JS}\n__eveAgent.describe({i})"), Phase::Describe),
                };
                run.slot = js_slot(&mut self.pages, tab, &js);
                run.phase = phase;
                run.since = Instant::now();
                false
            }
            Phase::Describe | Phase::Act => {
                let got = run.slot.borrow_mut().take();
                let Some(result) = got else {
                    if run.since.elapsed() > JS_TIMEOUT {
                        let r = self.ai.running.take().expect("위에서 확인");
                        self.ai_finish(r.call, Err("페이지가 응답하지 않습니다".into()));
                        return true;
                    }
                    return false;
                };
                if run.phase == Phase::Act {
                    let r = self.ai.running.take().expect("위에서 확인");
                    let mask = self.ai.perms.mask_private && r.call.name == "read_page";
                    let result = match result {
                        Ok(s) if s.starts_with("error:") => Err(s.trim_start_matches("error:").trim().to_string()),
                        Ok(s) if mask => Ok(perm::mask_private(&s)),
                        other => other,
                    };
                    self.ai_finish(r.call, result);
                    return true;
                }
                // 요소 정보 → 확인이 필요한지
                let mut r = self.ai.running.take().expect("위에서 확인");
                let el = result
                    .ok()
                    .and_then(|s| eve_ai::serde_json::from_str::<Value>(&s).ok())
                    .and_then(|v| Element::from_json(&v));
                let Some(el) = el else {
                    let i = r.call.input.get("index").and_then(Value::as_i64).unwrap_or(-1);
                    self.ai_finish(
                        r.call,
                        Err(format!("요소 {i}을(를) 찾지 못했습니다. 페이지가 바뀌었으면 read_page를 다시 하세요")),
                    );
                    return true;
                };
                let text = agent::describe_call(&r.call.name, &r.call.input, Some(&el));
                self.ai.set_tool(r.call.item, Some(text), ToolState::Running);
                r.call.el = Some(el);
                self.ai_gate(r.call);
                true
            }
        }
    }

    /// 누르기·입력을 실제로 한다
    fn ai_act(&mut self, call: Call) {
        let i = call.input.get("index").and_then(Value::as_i64).unwrap_or(-1);
        let js = match call.name.as_str() {
            "click" => format!("{AGENT_JS}\n__eveAgent.click({i})"),
            "type_text" => {
                let text = call.input.get("text").and_then(Value::as_str).unwrap_or("");
                let submit = call.input.get("submit").and_then(Value::as_bool).unwrap_or(false);
                format!("{AGENT_JS}\n__eveAgent.type({i}, {}, {submit})", serde_json(text))
            }
            _ => {
                self.ai_finish(call, Err("알 수 없는 동작".into()));
                return;
            }
        };
        let tab = self.tabs.get(self.active).map(|t| t.id).unwrap_or_default();
        let slot = js_slot(&mut self.pages, tab, &js);
        self.ai.running = Some(Running { call, phase: Phase::Act, slot, since: Instant::now() });
    }

    /// 확인 카드
    fn ai_confirm_text(&self) -> Option<ConfirmView> {
        let c = self.ai.confirm.as_ref()?;
        let d = c.decision.as_ref()?;
        let what = agent::describe_call(&c.name, &c.input, c.el.as_ref());
        let sensitive = d.sensitive();
        let title = if sensitive {
            format!("민감한 동작: {}", d.labels())
        } else {
            "이 동작을 허용할까요?".into()
        };
        let mut detail = if sensitive { what } else { format!("{} · {what}", d.labels()) };
        if sensitive {
            detail.push_str("\n페이지를 직접 확인한 뒤 허용하세요. 이 종류는 매번 묻습니다.");
        }
        Some(ConfirmView { title, detail, sensitive, allow_session: !sensitive })
    }

    fn ai_request(&mut self) {
        let key = self.ai_key();
        let job = spawn_chat(
            self.ai.cfg.clone(),
            key,
            agent::SYSTEM,
            agent::browser_tools(),
            self.ai.history.clone(),
            self.egui_ctx.clone(),
        );
        self.ai.job = Some(job);
    }

    /// 모든 진행 중인 일을 그만둔다 (도구 호출에는 "멈춤" 결과를 채운다)
    fn ai_abort(&mut self, why: &str) {
        if let Some(j) = &self.ai.job {
            j.cancel.store(true, Ordering::Relaxed);
        }
        let mut pending: Vec<Call> = Vec::new();
        pending.extend(self.ai.running.take().map(|r| r.call));
        pending.extend(self.ai.confirm.take());
        pending.extend(self.ai.queue.drain(..));
        for c in pending {
            self.ai.set_tool(c.item, None, ToolState::Denied);
            self.ai.results.push(Block::ToolResult { id: c.id, content: why.into(), is_error: true });
        }
        if !self.ai.results.is_empty() {
            let results = std::mem::take(&mut self.ai.results);
            self.ai.history.push(Message::tool_results(results));
            if self.ai.job.is_none() {
                self.ai.close_turn();
            }
        }
    }

    // ── 확장 ─────────────────────────────────────────────

    fn ai_make_extension(&mut self, request: String) {
        if self.ai.ext_job.is_some() {
            return;
        }
        if !self.ai_configured() {
            self.ai.ext_error = Some("먼저 AI를 연결해 주세요 (오른쪽 위 톱니)".into());
            return;
        }
        self.ai.ext_error = None;
        self.ai.ext_request = request.clone();
        let here = self.tabs.get(self.active).map(|t| t.url.clone()).filter(|u| u.starts_with("http"));
        let mut text = request;
        if let Some(u) = here {
            text.push_str(&format!("\n\n(지금 보고 있는 페이지: {u})"));
        }
        let job = spawn_chat(
            self.ai.cfg.clone(),
            self.ai_key(),
            ext::generator_system(),
            vec![ext::save_tool()],
            vec![Message::user(text)],
            self.egui_ctx.clone(),
        );
        self.ai.ext_job = Some(job);
    }

    fn ai_poll_ext(&mut self) {
        let Some(job) = &self.ai.ext_job else { return };
        let mut done = None;
        while let Ok(m) = job.rx.try_recv() {
            if let JobMsg::Done(r) = m {
                done = Some(r);
            }
        }
        let Some(r) = done else { return };
        self.ai.ext_job = None;
        let made = match r {
            Ok(reply) if matches!(reply.stop, Stop::Refusal(_)) => Err("AI가 이 확장은 만들지 않았습니다".to_string()),
            Ok(reply) => match reply.message.tool_uses().find(|(_, n, _)| *n == "save_extension") {
                Some((_, _, input)) => Extension::from_tool_input(input, &self.ai.ext_request),
                None => {
                    let t = reply.message.text();
                    Err(if t.trim().is_empty() {
                        "확장을 만들지 못했습니다. 다시 해 주세요".into()
                    } else {
                        t
                    })
                }
            },
            Err(AiError::Cancelled) => Err("멈췄습니다".into()),
            Err(e) => Err(e.to_string()),
        };
        match made {
            Ok(e) => {
                self.ai.rev += 1;
                let d = ExtDraft {
                    name: e.name.clone(),
                    description: e.description.clone(),
                    perms: ext::permissions(&e).into_iter().map(|p| (level(p.level), p.label)).collect(),
                    js: e.js.clone(),
                    css: e.css.clone(),
                    background: e.background.clone(),
                    rev: self.ai.rev,
                };
                self.ai.draft = Some((e, d));
            }
            Err(msg) => self.ai.ext_error = Some(msg),
        }
    }

    // ── AI 테마 ──────────────────────────────────────────

    fn ai_theme(&mut self, request: &str) {
        if self.ai.theme_job.is_some() {
            return;
        }
        if !self.ai_configured() {
            self.ai.theme_state = eve_ui::AiThemeState::Failed("먼저 AI를 연결해 주세요".into());
            return;
        }
        let job = spawn_chat(
            self.ai.cfg.clone(),
            self.ai_key(),
            eve_ai::theme::SYSTEM,
            vec![eve_ai::theme::theme_tool()],
            vec![Message::user(request.to_string())],
            self.egui_ctx.clone(),
        );
        self.ai.theme_job = Some(job);
        self.ai.theme_state = eve_ui::AiThemeState::Working;
    }

    fn ai_poll_theme(&mut self) {
        let Some(job) = &self.ai.theme_job else { return };
        let mut done = None;
        while let Ok(m) = job.rx.try_recv() {
            if let JobMsg::Done(r) = m {
                done = Some(r);
            }
        }
        let Some(r) = done else { return };
        self.ai.theme_job = None;
        let idea = match r {
            Ok(reply) if matches!(reply.stop, Stop::Refusal(_)) => Err("AI가 이 테마는 만들지 않았습니다".to_string()),
            Ok(reply) => eve_ai::theme::ThemeIdea::from_message(&reply.message),
            Err(AiError::Cancelled) => Err("멈췄습니다".into()),
            Err(e) => Err(e.to_string()),
        };
        match idea {
            Ok(idea) => {
                let at = self.cur_space;
                let cur = self.spaces[at].look_src();
                // 다시 만들면 처음 모양을 지키고, 다른 공간의 적용하지 않은 미리보기는 되돌린다
                if let Some((i, orig)) = crate::look::hold_original(&mut self.ai.theme_backup, at, &cur)
                    && i < self.spaces.len()
                {
                    self.spaces[i].set_look_src(orig);
                }
                self.spaces[at].set_look_src(crate::look::ai_preview(&cur, &idea));
                self.ai.theme_state = eve_ui::AiThemeState::Preview { name: idea.name };
                self.refresh_look();
            }
            Err(msg) => self.ai.theme_state = eve_ui::AiThemeState::Failed(msg),
        }
    }

    /// 미리 본 AI 테마를 적용(true) 또는 되돌린다(false)
    fn ai_theme_finish(&mut self, apply: bool) {
        if let Some((at, orig)) = self.ai.theme_backup.take()
            && !apply
            && at < self.spaces.len()
        {
            self.spaces[at].set_look_src(orig);
            if at == self.cur_space {
                self.refresh_look();
            }
        }
        self.ai.theme_state = eve_ui::AiThemeState::Idle;
    }

    pub(super) fn save_extensions(&self) {
        let Some(p) = &self.ai.ext_path else { return };
        let text = ext::save_all(&self.exts);
        if let Err(e) = std::fs::write(p, text) {
            eprintln!("확장 목록을 저장하지 못했습니다: {e}");
        }
    }

    /// AI·확장 명령. 처리했으면 true
    pub(super) fn ai_command(&mut self, c: &eve_ui::Command) -> bool {
        use eve_ui::Command as C;
        match c {
            C::ToggleAiPanel => {
                if self.chrome.ai.open && self.chrome.ai.pane == eve_ui::side::SidePane::Ai {
                    self.chrome.ai.open = false;
                } else {
                    self.chrome.ai.show(AiTab::Chat);
                }
                self.focus_page(self.active_page(), !self.chrome.ai.open);
            }
            C::ShowExtensions => self.chrome.ai.show(AiTab::Extensions),
            C::AiTheme(text) => self.ai_theme(text),
            C::AiThemeApply => self.ai_theme_finish(true),
            C::AiThemeUndo => self.ai_theme_finish(false),
            C::AiAsk(text) => {
                if !self.chrome.ai.open {
                    self.chrome.ai.show(AiTab::Chat);
                }
                self.chrome.ai.tab = AiTab::Chat;
                if self.ai.busy() {
                    return true;
                }
                if !self.ai_configured() {
                    self.ai.notice("먼저 AI를 연결해 주세요", true);
                    return true;
                }
                self.ai.items.push(ChatItem::User(text.clone()));
                let ctx = match self.tabs.get(self.active) {
                    Some(t) if !t.is_blank() => format!("\n\n[지금 탭: {} — {}]", t.title, t.url),
                    _ => "\n\n[지금 탭: 새 탭(빈 페이지)]".to_string(),
                };
                self.ai.history.push(Message::user(format!("{text}{ctx}")));
                self.ai.steps = 0;
                self.ai_request();
            }
            C::AiStop => {
                self.ai_abort("사용자가 멈췄습니다");
                for j in [&self.ai.ext_job, &self.ai.theme_job].into_iter().flatten() {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            }
            C::AiConfirm(choice) => {
                if let Some(call) = self.ai.confirm.take() {
                    match choice {
                        AiChoice::Deny => {
                            self.ai.set_tool(call.item, None, ToolState::Denied);
                            self.ai.results.push(Block::ToolResult {
                                id: call.id,
                                content: "사용자가 이 동작을 거절했습니다. 다시 시도하지 말고 어떻게 할지 물어보세요."
                                    .into(),
                                is_error: true,
                            });
                        }
                        AiChoice::Once => self.ai_execute(call),
                        AiChoice::Session => {
                            // 이 대화 동안 같은 종류는 묻지 않는다 (민감한 종류는 빼고)
                            if let Some(d) = &call.decision {
                                self.ai.session.extend(d.acts.iter().filter(|a| !a.sensitive()));
                            }
                            self.ai_execute(call);
                        }
                    }
                }
            }
            C::AiSetPerm { act, policy } => {
                if let (Some(a), Some(p)) = (Act::from_key(act), Policy::from_key(policy)) {
                    self.ai.perms.set(a, p);
                    // 더 엄하게 바꾸면 이 대화의 "계속 허용"도 거둔다
                    if p != Policy::Allow {
                        self.ai.session.remove(&a);
                    }
                }
            }
            C::AiBlockSite(h) => self.ai.perms.block_site(h),
            C::AiUnblockSite(h) => self.ai.perms.unblock_site(h),
            C::AiToggleMask => self.ai.perms.mask_private = !self.ai.perms.mask_private,
            C::AiShowPermissions => self.chrome.ai.show_permissions(),
            C::AiNewChat => {
                self.ai_abort("새 대화를 시작했습니다");
                self.ai.session.clear();
                self.ai.items.clear();
                self.ai.history.clear();
                self.ai.results.clear();
                self.ai.job = None;
            }
            C::AiSetup(s) => {
                let kind = Kind::from_key(&s.kind).unwrap_or(Kind::Claude);
                self.ai.cfg = Config {
                    kind,
                    model: s.model.trim().to_string(),
                    base_url: s.base_url.trim().trim_end_matches('/').to_string(),
                    effort: s.effort.clone(),
                };
                if !s.key.trim().is_empty() {
                    match self.vault.as_mut() {
                        Some(v) => {
                            if let Err(e) = v.set_secret(&Ai::secret_name(kind), s.key.trim()) {
                                self.ai.notice(format!("키를 저장하지 못했습니다: {e}"), true);
                            }
                        }
                        None => {
                            self.ai.notice("보관함을 열 수 없어 키를 저장하지 못했습니다 (--profile 없이 실행?)", true)
                        }
                    }
                }
            }
            C::AiMakeExtension(req) => {
                self.chrome.ai.show(AiTab::Extensions);
                self.ai.draft = None;
                self.ai_make_extension(req.clone());
            }
            C::ExtRetry => {
                let req = self.ai.ext_request.clone();
                self.ai.draft = None;
                self.ai_make_extension(req);
            }
            C::ExtDiscard => self.ai.draft = None,
            C::ExtInstall { js, css, background } => {
                if let Some((mut e, _)) = self.ai.draft.take() {
                    e.js = js.clone();
                    e.css = css.clone();
                    e.background = background.clone();
                    // 지금 페이지에 맞으면 바로 넣는다
                    if let Some(p) = self.active_page()
                        && let Some(u) = self.page_url(p)
                        && let Some(script) = ext::page_script(std::slice::from_ref(&e), &u)
                    {
                        self.pages.engine.eval(p, &script);
                    }
                    self.exts.push(e);
                    self.save_extensions();
                    self.ext_load(self.exts.len() - 1);
                }
            }
            C::ExtToggle(i) => {
                if let Some(e) = self.exts.get_mut(*i) {
                    e.enabled = !e.enabled;
                    let (id, on) = (e.id.clone(), e.enabled);
                    if on {
                        self.ext_load(*i);
                    } else {
                        self.ext_unload(&id);
                    }
                }
                self.save_extensions();
            }
            C::ExtDelete(i) => {
                if *i < self.exts.len() {
                    let e = self.exts.remove(*i);
                    self.ext_forget(&e.id);
                }
                self.save_extensions();
            }
            _ => return false,
        }
        self.window.request_redraw();
        true
    }
}

fn serde_json(s: &str) -> String {
    eve_ai::Value::String(s.to_string()).to_string()
}
