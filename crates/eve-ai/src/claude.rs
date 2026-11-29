//! Anthropic Messages API (raw HTTP + SSE).
//!
//! - 생각: adaptive, 깊이는 `output_config.effort`로 (temperature 같은 표본 추출 값은 보내지 않는다)
//! - 도구: `tool_choice`는 기본(auto). 스트리밍이므로 `eager_input_streaming`을 켜고 입력은 직접 검사한다
//! - 안전 장치가 거절하면(`refusal`) 서버가 다른 모델로 이어 가도록 `fallbacks: "default"`
//! - 답의 내용 블록(생각 블록 포함)은 원본 그대로 다음 요청에 다시 보낸다
//! - 프롬프트 캐시: 맨 위 `cache_control`로 대화 앞부분을 캐시한다 (에이전트 반복이 싸지고 빨라진다)

use serde_json::{Value, json};

use crate::sse::Event as SseEvent;
use crate::{AiError, Block, Config, Event, Message, Reply, Role, Stop, Tool, parse_input};

pub const API_VERSION: &str = "2026-10-21";
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const MAX_TOKENS: u32 = 32000;

/// 서버 대체 모델(`fallbacks`)을 받는 모델
pub fn uses_fallbacks(model: &str) -> bool {
    matches!(model, "claude-fable-5-2" | "claude-fable-5-1" | "claude-opus-5-5" | "claude-opus-5" | "claude-sonnet-5-5")
}

pub fn request_body(cfg: &Config, system: &str, tools: &[Tool], history: &[Message]) -> Value {
    let mut body = json!({
        "model": cfg.model,
        "max_tokens": MAX_TOKENS,
        "stream": true,
        "thinking": { "type": "adaptive" },
        "output_config": { "effort": cfg.effort },
        "cache_control": { "type": "ephemeral" },
        "messages": history.iter().map(message).collect::<Vec<_>>(),
    });
    let o = body.as_object_mut().expect("object");
    if !system.is_empty() {
        o.insert("system".into(), json!(system));
    }
    if !tools.is_empty() {
        let t: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.schema,
                    "eager_input_streaming": true,
                })
            })
            .collect();
        o.insert("tools".into(), Value::Array(t));
    }
    if uses_fallbacks(&cfg.model) {
        o.insert("fallbacks".into(), json!("default"));
    }
    body
}

fn message(m: &Message) -> Value {
    let role = match m.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    if let Some(raw) = &m.raw {
        return json!({ "role": role, "content": raw });
    }
    // 도구 결과는 사용자 메시지의 맨 앞에 와야 한다
    let mut content: Vec<Value> = Vec::new();
    for b in m.blocks.iter().filter(|b| matches!(b, Block::ToolResult { .. })) {
        if let Block::ToolResult { id, content: c, is_error } = b {
            content.push(json!({ "type": "tool_result", "tool_use_id": id, "content": c, "is_error": is_error }));
        }
    }
    for b in &m.blocks {
        match b {
            Block::Text(t) if !t.is_empty() => content.push(json!({ "type": "text", "text": t })),
            Block::ToolUse { id, name, input } => {
                content.push(json!({ "type": "tool_use", "id": id, "name": name, "input": input }))
            }
            _ => {}
        }
    }
    json!({ "role": role, "content": content })
}

/// 스트림을 받아 답을 모은다
#[derive(Default)]
pub struct Acc {
    blocks: Vec<Value>,
    /// 도구 입력 JSON 조각 (블록 번호별)
    partial: Vec<String>,
    stop: Option<String>,
    stop_details: Option<Value>,
    model: Option<String>,
}

impl Acc {
    pub fn feed(&mut self, ev: &SseEvent, on: &mut impl FnMut(Event)) -> Result<(), AiError> {
        if ev.data.is_empty() {
            return Ok(());
        }
        let v: Value = serde_json::from_str(&ev.data).map_err(|e| AiError::Failed(format!("응답 해석: {e}")))?;
        let kind = v.get("type").and_then(Value::as_str).unwrap_or(&ev.name);
        match kind {
            "message_start" => {
                self.model = v.pointer("/message/model").and_then(Value::as_str).map(str::to_string);
            }
            "content_block_start" => {
                let i = index(&v);
                let mut block = v.get("content_block").cloned().unwrap_or(json!({}));
                if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                    on(Event::ToolStart(block.get("name").and_then(Value::as_str).unwrap_or("").to_string()));
                    block["input"] = json!({});
                }
                if self.blocks.len() <= i {
                    self.blocks.resize(i + 1, Value::Null);
                    self.partial.resize(i + 1, String::new());
                }
                self.blocks[i] = block;
            }
            "content_block_delta" => {
                let i = index(&v);
                let Some(block) = self.blocks.get_mut(i) else { return Ok(()) };
                let d = v.get("delta").cloned().unwrap_or_default();
                let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                match d.get("type").and_then(Value::as_str).unwrap_or("") {
                    "text_delta" => {
                        let t = s("text");
                        append(block, "text", &t);
                        on(Event::Text(t));
                    }
                    "thinking_delta" => append(block, "thinking", &s("thinking")),
                    "signature_delta" => block["signature"] = json!(s("signature")),
                    "input_json_delta" => self.partial[i].push_str(&s("partial_json")),
                    _ => {}
                }
            }
            "content_block_stop" => {
                let i = index(&v);
                if let Some(block) = self.blocks.get_mut(i)
                    && block.get("type").and_then(Value::as_str) == Some("tool_use")
                {
                    block["input"] = parse_input(&self.partial[i]);
                }
            }
            "message_delta" => {
                if let Some(r) = v.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop = Some(r.to_string());
                }
                if let Some(d) = v.pointer("/delta/stop_details").filter(|d| !d.is_null()) {
                    self.stop_details = Some(d.clone());
                }
            }
            "error" => {
                let msg = v.pointer("/error/message").and_then(Value::as_str).unwrap_or("알 수 없는 오류");
                let t = v.pointer("/error/type").and_then(Value::as_str).unwrap_or("");
                let head = if t == "overloaded_error" {
                    "서버가 바쁩니다. 잠시 뒤 다시 해 주세요: "
                } else {
                    ""
                };
                return Err(AiError::Failed(format!("{head}{msg}")));
            }
            _ => {} // ping, message_stop 등
        }
        Ok(())
    }

    pub fn finish(self, requested: &str) -> Result<Reply, AiError> {
        let model = self.model.unwrap_or_else(|| requested.to_string());
        let stop = match self.stop.as_deref() {
            Some("end_turn") | Some("stop_sequence") | None => Stop::End,
            Some("tool_use") => Stop::ToolUse,
            Some("max_tokens") | Some("model_context_window_exceeded") => Stop::MaxTokens,
            Some("refusal") => Stop::Refusal(
                self.stop_details
                    .as_ref()
                    .and_then(|d| d.get("explanation").or_else(|| d.get("category")))
                    .and_then(Value::as_str)
                    .map(str::to_string),
            ),
            Some(other) => Stop::Other(other.to_string()),
        };
        let raw: Vec<Value> = self.blocks.into_iter().filter(|b| !b.is_null()).collect();
        if matches!(stop, Stop::Refusal(_)) {
            // 거절: 받은 일부는 버리고 도구도 실행하지 않는다
            return Ok(Reply { message: Message { role: Role::Assistant, blocks: vec![], raw: None }, stop, model });
        }
        let raw = echo_form(raw);
        let blocks = raw
            .iter()
            .filter_map(|b| match b.get("type").and_then(Value::as_str) {
                Some("text") => Some(Block::Text(b.get("text").and_then(Value::as_str).unwrap_or("").into())),
                Some("tool_use") => Some(Block::ToolUse {
                    id: b.get("id").and_then(Value::as_str).unwrap_or("").into(),
                    name: b.get("name").and_then(Value::as_str).unwrap_or("").into(),
                    input: b.get("input").cloned().unwrap_or(json!({})),
                }),
                _ => None,
            })
            .collect();
        Ok(Reply { message: Message { role: Role::Assistant, blocks, raw: Some(raw) }, stop, model })
    }
}

fn index(v: &Value) -> usize {
    v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize
}

fn append(block: &mut Value, key: &str, s: &str) {
    let cur = block.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    if let Some(o) = block.as_object_mut() {
        o.insert(key.into(), Value::String(cur + s));
    }
}

/// 다시 보낼 모양: 답 도중에 대체 모델로 넘어갔으면, 마지막 `fallback` 블록 앞의 생각·도구 호출 등은 빼고
/// 글 블록과 `fallback` 블록(자리 그대로)만 남긴다
fn echo_form(raw: Vec<Value>) -> Vec<Value> {
    let ty = |b: &Value| b.get("type").and_then(Value::as_str).unwrap_or("").to_string();
    let Some(last_fb) = raw.iter().rposition(|b| ty(b) == "fallback") else { return raw };
    raw.into_iter().enumerate().filter(|(i, b)| *i >= last_fb || ty(b) == "text").map(|(_, b)| b).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sse::Sse;
    use std::sync::Arc;

    fn tool() -> Tool {
        Tool {
            name: "read_page".into(),
            description: "Read the page".into(),
            schema: json!({"type":"object","properties":{},"additionalProperties":false}),
        }
    }

    #[test]
    fn body_has_current_api_shape() {
        let cfg = Config::claude();
        let b = request_body(&cfg, "sys", &[tool()], &[Message::user("hi")]);
        assert_eq!(b["model"], "claude-opus-5-5");
        assert_eq!(b["thinking"]["type"], "adaptive");
        assert_eq!(b["output_config"]["effort"], "medium");
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["stream"], true);
        assert_eq!(b["tools"][0]["eager_input_streaming"], true);
        assert!(b.get("temperature").is_none());
        assert!(b.get("tool_choice").is_none());
        assert_eq!(b["messages"][0]["content"][0]["text"], "hi");
        let mut h = cfg.clone();
        h.model = "claude-haiku-5-5".into();
        assert!(request_body(&h, "", &[], &[]).get("fallbacks").is_none());
    }

    #[test]
    fn tool_results_come_first_and_raw_is_echoed() {
        let m = Message {
            role: Role::User,
            blocks: vec![
                Block::Text("note".into()),
                Block::ToolResult { id: "t1".into(), content: "ok".into(), is_error: false },
            ],
            raw: None,
        };
        let v = message(&m);
        assert_eq!(v["content"][0]["type"], "tool_result");
        assert_eq!(v["content"][1]["type"], "text");
        let raw = vec![json!({"type":"thinking","thinking":"","signature":"sig"})];
        let a = Message { role: Role::Assistant, blocks: vec![], raw: Some(raw.clone()) };
        assert_eq!(message(&a)["content"], json!(raw));
    }

    const STREAM: &str = concat!(
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-opus-5-5\"}}\n\n",
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\",\"signature\":\"\"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"SIG\"}}\n\n",
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: ping\ndata: {\"type\":\"ping\"}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"페이지를 \"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"읽을게요\"}}\n\n",
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"click\",\"input\":{}}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"index\\\": \"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"3}\"}}\n\n",
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":2}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":9}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
    );

    #[test]
    fn stream_builds_reply_with_tool_call_and_thinking() {
        let mut sse = Sse::default();
        let mut acc = Acc::default();
        let mut text = String::new();
        let mut tools = Vec::new();
        // 바이트 단위로 쪼개 넣어도 같아야 한다
        for b in STREAM.as_bytes().chunks(7) {
            for ev in sse.push(b) {
                acc.feed(&ev, &mut |e| match e {
                    Event::Text(t) => text.push_str(&t),
                    Event::ToolStart(n) => tools.push(n),
                })
                .unwrap();
            }
        }
        let r = acc.finish("claude-opus-5-5").unwrap();
        assert_eq!(text, "페이지를 읽을게요");
        assert_eq!(tools, vec!["click"]);
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(r.message.text(), "페이지를 읽을게요");
        let calls: Vec<_> = r.message.tool_uses().collect();
        assert_eq!(calls, vec![("toolu_1", "click", &json!({"index": 3}))]);
        // 생각 블록은 서명과 함께 원본 그대로
        let raw = r.message.raw.unwrap();
        assert_eq!(raw[0], json!({"type":"thinking","thinking":"","signature":"SIG"}));
        assert_eq!(raw[2]["input"], json!({"index": 3}));
    }

    #[test]
    fn refusal_drops_partial_output() {
        let s = concat!(
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"part\"}}\n\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"refusal\",\"stop_details\":{\"type\":\"refusal\",\"category\":\"cyber\"}}}\n\n",
        );
        let mut sse = Sse::default();
        let mut acc = Acc::default();
        for ev in sse.push(s.as_bytes()) {
            acc.feed(&ev, &mut |_| {}).unwrap();
        }
        let r = acc.finish("m").unwrap();
        assert_eq!(r.stop, Stop::Refusal(Some("cyber".into())));
        assert!(r.message.blocks.is_empty());
    }

    #[test]
    fn bad_tool_json_is_marked_not_run() {
        assert_eq!(parse_input("{\"index\": 3"), json!({"__invalid_json": "{\"index\": 3"}));
        assert_eq!(parse_input(""), json!({}));
    }

    #[test]
    fn fallback_echo_keeps_text_and_boundary() {
        let raw = vec![
            json!({"type":"thinking","thinking":"","signature":"a"}),
            json!({"type":"text","text":"partial"}),
            json!({"type":"tool_use","id":"x","name":"n","input":{}}),
            json!({"type":"fallback","from":{"model":"a"},"to":{"model":"b"}}),
            json!({"type":"thinking","thinking":"","signature":"b"}),
            json!({"type":"text","text":"rest"}),
        ];
        let e = echo_form(raw);
        let types: Vec<&str> = e.iter().map(|b| b["type"].as_str().unwrap()).collect();
        assert_eq!(types, vec!["text", "fallback", "thinking", "text"]);
    }

    #[test]
    fn end_to_end_against_mock_server() {
        let (base, h) = crate::tests::mock("200 OK", STREAM.into());
        let mut cfg = Config::claude();
        cfg.base_url = base;
        let r = crate::chat(&cfg, Some("sk-test"), "sys", &[tool()], &[Message::user("hi")], Arc::default(), |_| {})
            .unwrap();
        assert_eq!(r.stop, Stop::ToolUse);
        let (head, body) = h.join().unwrap();
        let head = head.to_lowercase();
        assert!(head.starts_with("post /v1/messages "));
        assert!(head.contains("x-api-key: sk-test"));
        assert!(head.contains("anthropic-version: 2026-10-21"));
        assert!(head.contains("anthropic-beta: server-side-fallback-2026-07-01"));
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["system"], "sys");
    }
}
