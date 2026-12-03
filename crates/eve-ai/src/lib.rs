//! Eve의 AI 백엔드 (`docs/phase5.md`).
//!
//! - [`Kind::Claude`]: Anthropic Messages API (`/v1/messages`)
//! - [`Kind::OpenAi`]: OpenAI 호환 `/chat/completions`. Ollama·LM Studio·llama.cpp 서버 같은 로컬 LLM도 이 길
//!
//! [`chat`]은 요청 하나를 보내고 스트리밍으로 받아, 글자가 생기는 대로 [`Event`]를 넘기고
//! 끝나면 모델의 답([`Reply`])을 돌려준다. 도구 실행과 반복(에이전트 루프)은 앱이 한다.
//! 끝날 때까지 기다리므로 백그라운드 스레드에서 부른다.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use eve_net::NetError;
pub use serde_json::{self, Value, json};

pub mod agent;
pub mod boost;
mod claude;
pub mod ext;
mod openai;
pub mod perm;
pub mod read;
pub mod sse;
pub mod theme;

/// 연결이 조용해도 기다리는 시간 (로컬 모델은 처음 불러오는 데 오래 걸린다)
const IDLE_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Claude,
    OpenAi,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Claude => "claude",
            Kind::OpenAi => "openai",
        }
    }

    pub fn from_key(s: &str) -> Option<Kind> {
        match s {
            "claude" => Some(Kind::Claude),
            "openai" => Some(Kind::OpenAi),
            _ => None,
        }
    }
}

/// 어디에 어떤 모델로 묻는가 (키는 따로: 보관함에 암호화해 둔다)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub kind: Kind,
    pub model: String,
    /// API 주소 (끝의 `/`는 없어도 된다)
    pub base_url: String,
    /// Claude의 생각 깊이: low / medium / high / xhigh / max
    pub effort: String,
}

pub const CLAUDE_MODELS: [&str; 3] = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"];

impl Config {
    pub fn claude() -> Config {
        Config {
            kind: Kind::Claude,
            model: CLAUDE_MODELS[0].into(),
            base_url: "https://api.anthropic.com".into(),
            effort: "medium".into(),
        }
    }

    /// 로컬 Ollama 기본값
    pub fn local() -> Config {
        Config {
            kind: Kind::OpenAi,
            model: "llama3.2".into(),
            base_url: "http://localhost:11434/v1".into(),
            effort: "medium".into(),
        }
    }

    /// 키 없이도 쓸 수 있는가 (로컬 서버)
    pub fn key_optional(&self) -> bool {
        self.kind == Kind::OpenAi && is_local_url(&self.base_url)
    }
}

fn is_local_url(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', ':']).next().unwrap_or("");
    host == "localhost" || host.starts_with("127.") || rest.starts_with("[::1]")
}

/// 모델이 부를 수 있는 도구
#[derive(Clone, Debug)]
pub struct Tool {
    pub name: String,
    pub description: String,
    /// JSON Schema (object)
    pub schema: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Text(String),
    /// 모델이 도구를 불렀다. 입력이 올바른 JSON이 아니면 `input`은 `{"__invalid_json": 원문}`
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        id: String,
        content: String,
        is_error: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub role: Role,
    pub blocks: Vec<Block>,
    /// Claude 답의 내용 블록 원본. 생각 블록 등을 손대지 않고 그대로 다시 보내야 한다
    pub raw: Option<Vec<Value>>,
}

impl Message {
    pub fn user(text: impl Into<String>) -> Message {
        Message { role: Role::User, blocks: vec![Block::Text(text.into())], raw: None }
    }

    pub fn tool_results(results: Vec<Block>) -> Message {
        Message { role: Role::User, blocks: results, raw: None }
    }

    /// 글 블록을 이어 붙인 것
    pub fn text(&self) -> String {
        self.blocks
            .iter()
            .filter_map(|b| if let Block::Text(t) = b { Some(t.as_str()) } else { None })
            .collect::<Vec<_>>()
            .join("")
    }

    pub fn tool_uses(&self) -> impl Iterator<Item = (&str, &str, &Value)> {
        self.blocks.iter().filter_map(|b| match b {
            Block::ToolUse { id, name, input } => Some((id.as_str(), name.as_str(), input)),
            _ => None,
        })
    }
}

/// 받는 도중 알림
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// 새 글 조각
    Text(String),
    /// 도구를 부르기 시작했다 (입력은 아직)
    ToolStart(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// 답을 마쳤다
    End,
    /// 도구 결과를 기다린다
    ToolUse,
    /// 답이 길이 한도에서 잘렸다
    MaxTokens,
    /// 모델(또는 안전 장치)이 답하지 않기로 했다. 받은 글은 버린다
    Refusal(Option<String>),
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub message: Message,
    pub stop: Stop,
    /// 실제로 답한 모델 (대체 모델로 넘어갔을 수 있다)
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiError {
    NoKey,
    Cancelled,
    /// 사용자에게 보여 줄 설명
    Failed(String),
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AiError::NoKey => write!(f, "API 키가 없습니다. AI 설정에서 키를 넣어 주세요"),
            AiError::Cancelled => write!(f, "멈췄습니다"),
            AiError::Failed(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for AiError {}

/// 네트워크 오류 → 사용자에게 알맞은 말
fn friendly(cfg: &Config, e: NetError) -> AiError {
    match e {
        NetError::Cancelled => AiError::Cancelled,
        NetError::Timeout => AiError::Failed("응답이 없어 기다리기를 그만뒀습니다".into()),
        NetError::Status { status, body } => {
            let detail = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| {
                    v.pointer("/error/message")
                        .or_else(|| v.pointer("/error"))
                        .and_then(|m| m.as_str().map(str::to_string))
                })
                .unwrap_or_else(|| body.chars().take(200).collect());
            let head = match status {
                401 | 403 => "API 키가 맞지 않거나 권한이 없습니다",
                404 => "주소나 모델 이름을 찾지 못했습니다",
                429 => "요청이 너무 많습니다. 잠시 뒤 다시 해 주세요",
                529 | 503 => "서버가 바쁩니다. 잠시 뒤 다시 해 주세요",
                400 => "요청을 받아들이지 않았습니다",
                _ => "서버 오류",
            };
            AiError::Failed(format!("{head} (HTTP {status}): {detail}"))
        }
        NetError::Other(s) => {
            if cfg.kind == Kind::OpenAi && is_local_url(&cfg.base_url) && s.contains("연결") {
                AiError::Failed(format!(
                    "로컬 LLM 서버({})에 연결할 수 없습니다. Ollama 같은 서버가 켜져 있는지 확인해 주세요",
                    cfg.base_url
                ))
            } else {
                AiError::Failed(format!("연결 오류: {}", s.trim_start_matches("연결: ")))
            }
        }
    }
}

/// 요청 하나: 보내고, 스트리밍으로 받고, 답을 돌려준다
pub fn chat(
    cfg: &Config,
    key: Option<&str>,
    system: &str,
    tools: &[Tool],
    history: &[Message],
    cancel: Arc<AtomicBool>,
    mut on_event: impl FnMut(Event),
) -> Result<Reply, AiError> {
    let key = key.map(str::trim).filter(|k| !k.is_empty());
    if key.is_none() && !cfg.key_optional() {
        return Err(AiError::NoKey);
    }
    let base = cfg.base_url.trim_end_matches('/');
    let mut sse = sse::Sse::default();
    let mut failure: Option<AiError> = None;
    match cfg.kind {
        Kind::Claude => {
            let url = format!("{base}/v1/messages");
            let body = claude::request_body(cfg, system, tools, history);
            let mut req = eve_net::Request::post_json(&url, body.to_string().into_bytes(), IDLE_TIMEOUT)
                .header("anthropic-version", claude::API_VERSION)
                .header("accept", "text/event-stream")
                .cancel(cancel);
            if claude::uses_fallbacks(&cfg.model) {
                req = req.header("anthropic-beta", claude::FALLBACK_BETA);
            }
            if let Some(k) = key {
                req = req.header("x-api-key", k);
            }
            let mut acc = claude::Acc::default();
            let r = eve_net::send(req, |chunk| {
                for ev in sse.push(chunk) {
                    if let Err(e) = acc.feed(&ev, &mut on_event) {
                        failure = Some(e);
                        return false;
                    }
                }
                true
            });
            r.map(|_| acc)
                .map_err(|e| friendly(cfg, e))
                .and_then(|acc| failure.take().map_or_else(|| acc.finish(&cfg.model), Err))
        }
        Kind::OpenAi => {
            let url = format!("{base}/chat/completions");
            let body = openai::request_body(cfg, system, tools, history);
            let mut req = eve_net::Request::post_json(&url, body.to_string().into_bytes(), IDLE_TIMEOUT)
                .header("accept", "text/event-stream")
                .cancel(cancel);
            if let Some(k) = key {
                req = req.header("authorization", format!("Bearer {k}"));
            }
            let mut acc = openai::Acc::default();
            let r = eve_net::send(req, |chunk| {
                for ev in sse.push(chunk) {
                    if let Err(e) = acc.feed(&ev, &mut on_event) {
                        failure = Some(e);
                        return false;
                    }
                }
                true
            });
            r.map(|_| acc)
                .map_err(|e| friendly(cfg, e))
                .and_then(|acc| failure.take().map_or_else(|| acc.finish(&cfg.model), Err))
        }
    }
}

/// 도구 입력 JSON 해석. 비었으면 `{}`, 올바르지 않으면 `{"__invalid_json": 원문}`
fn parse_input(raw: &str) -> Value {
    if raw.trim().is_empty() {
        return json!({});
    }
    match serde_json::from_str::<Value>(raw) {
        Ok(v) if v.is_object() => v,
        _ => json!({ "__invalid_json": raw }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    /// 요청 하나를 받고 SSE 본문을 보내는 흉내 서버. 받은 본문을 돌려준다
    pub(crate) fn mock(status: &'static str, body: String) -> (String, std::thread::JoinHandle<(String, String)>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut head = String::new();
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                head.push_str(&line);
                if line == "\r\n" {
                    break;
                }
            }
            let mut b = vec![0; len];
            r.read_exact(&mut b).unwrap();
            let mut s = s;
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            (head, String::from_utf8(b).unwrap())
        });
        (format!("http://{addr}"), h)
    }

    #[test]
    fn needs_key_unless_local() {
        let mut c = Config::claude();
        let r = chat(&c, None, "", &[], &[Message::user("hi")], Arc::default(), |_| {});
        assert_eq!(r.unwrap_err(), AiError::NoKey);
        c = Config::local();
        assert!(c.key_optional());
        c.base_url = "https://api.openai.com/v1".into();
        assert!(!c.key_optional());
    }

    #[test]
    fn friendly_errors() {
        let c = Config::claude();
        let e = friendly(
            &c,
            NetError::Status {
                status: 401,
                body: r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#
                    .into(),
            },
        );
        assert_eq!(e, AiError::Failed("API 키가 맞지 않거나 권한이 없습니다 (HTTP 401): invalid x-api-key".into()));
        let l = Config::local();
        let e = friendly(&l, NetError::Other("연결: tcp connect error".into()));
        assert!(e.to_string().contains("Ollama"));
    }

    #[test]
    fn api_error_reaches_the_user() {
        let (base, h) = mock("400 Bad Request", r#"{"error":{"message":"model not found"}}"#.into());
        let mut c = Config::claude();
        c.base_url = base;
        let e = chat(&c, Some("k"), "", &[], &[Message::user("hi")], Arc::default(), |_| {}).unwrap_err();
        assert!(e.to_string().contains("model not found"), "{e}");
        h.join().unwrap();
    }
}
