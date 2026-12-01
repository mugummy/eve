//! OpenAI 호환 `/chat/completions` (Ollama·LM Studio·llama.cpp 서버 등 로컬 LLM 포함). 스트리밍 + 함수 호출.

use serde_json::{Value, json};

use crate::sse::Event as SseEvent;
use crate::{AiError, Block, Config, Event, Message, Reply, Role, Stop, Tool, parse_input};

pub fn request_body(cfg: &Config, system: &str, tools: &[Tool], history: &[Message]) -> Value {
    let mut msgs: Vec<Value> = Vec::new();
    if !system.is_empty() {
        msgs.push(json!({ "role": "system", "content": system }));
    }
    for m in history {
        match m.role {
            Role::User => {
                // 도구 결과는 각각 role=tool 메시지
                for b in &m.blocks {
                    if let Block::ToolResult { id, content, is_error } = b {
                        let c = if *is_error { format!("오류: {content}") } else { content.clone() };
                        msgs.push(json!({ "role": "tool", "tool_call_id": id, "content": c }));
                    }
                }
                let text = m.text();
                if !text.is_empty() {
                    msgs.push(json!({ "role": "user", "content": text }));
                }
            }
            Role::Assistant => {
                let calls: Vec<Value> = m
                    .tool_uses()
                    .map(|(id, name, input)| {
                        json!({ "id": id, "type": "function", "function": { "name": name, "arguments": input.to_string() } })
                    })
                    .collect();
                let mut v = json!({ "role": "assistant", "content": m.text() });
                if !calls.is_empty() {
                    v["tool_calls"] = Value::Array(calls);
                }
                msgs.push(v);
            }
        }
    }
    let mut body = json!({ "model": cfg.model, "stream": true, "messages": msgs });
    if !tools.is_empty() {
        body["tools"] = tools
            .iter()
            .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.schema } }))
            .collect();
    }
    body
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    args: String,
}

#[derive(Default)]
pub struct Acc {
    text: String,
    calls: Vec<Call>,
    finish: Option<String>,
    model: Option<String>,
}

impl Acc {
    pub fn feed(&mut self, ev: &SseEvent, on: &mut impl FnMut(Event)) -> Result<(), AiError> {
        let data = ev.data.trim();
        if data.is_empty() || data == "[DONE]" {
            return Ok(());
        }
        let v: Value = serde_json::from_str(data).map_err(|e| AiError::Failed(format!("응답 해석: {e}")))?;
        if let Some(err) = v.get("error") {
            let msg = err.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| err.to_string());
            return Err(AiError::Failed(msg));
        }
        if self.model.is_none() {
            self.model = v.get("model").and_then(Value::as_str).map(str::to_string);
        }
        let Some(choice) = v.pointer("/choices/0") else { return Ok(()) };
        if let Some(d) = choice.get("delta") {
            if let Some(t) = d.get("content").and_then(Value::as_str)
                && !t.is_empty()
            {
                self.text.push_str(t);
                on(Event::Text(t.to_string()));
            }
            for tc in d.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
                let i = tc.get("index").and_then(Value::as_u64).unwrap_or(self.calls.len() as u64) as usize;
                if self.calls.len() <= i {
                    self.calls.resize_with(i + 1, Call::default);
                }
                let c = &mut self.calls[i];
                if let Some(id) = tc.get("id").and_then(Value::as_str) {
                    c.id = id.to_string();
                }
                if let Some(f) = tc.get("function") {
                    if let Some(n) = f.get("name").and_then(Value::as_str)
                        && !n.is_empty()
                        && c.name.is_empty()
                    {
                        c.name = n.to_string();
                        on(Event::ToolStart(c.name.clone()));
                    }
                    // 대부분 조각 글이지만, 어떤 서버(Ollama)는 객체를 통째로 보낸다
                    match f.get("arguments") {
                        Some(Value::String(s)) => c.args.push_str(s),
                        Some(o @ Value::Object(_)) => c.args = o.to_string(),
                        _ => {}
                    }
                }
            }
        }
        if let Some(r) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish = Some(r.to_string());
        }
        Ok(())
    }

    pub fn finish(self, requested: &str) -> Result<Reply, AiError> {
        let mut blocks = Vec::new();
        if !self.text.is_empty() {
            blocks.push(Block::Text(self.text));
        }
        let has_calls = !self.calls.is_empty();
        for (i, c) in self.calls.into_iter().enumerate().filter(|(_, c)| !c.name.is_empty()) {
            let id = if c.id.is_empty() { format!("call_{i}") } else { c.id };
            blocks.push(Block::ToolUse { id, name: c.name, input: parse_input(&c.args) });
        }
        let stop = match self.finish.as_deref() {
            Some("tool_calls") | Some("function_call") => Stop::ToolUse,
            _ if has_calls => Stop::ToolUse,
            Some("length") => Stop::MaxTokens,
            Some("content_filter") => Stop::Refusal(None),
            _ => Stop::End,
        };
        if matches!(stop, Stop::Refusal(_)) {
            blocks.clear();
        }
        Ok(Reply {
            message: Message { role: Role::Assistant, blocks, raw: None },
            stop,
            model: self.model.unwrap_or_else(|| requested.to_string()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sse::Sse;
    use std::sync::Arc;

    #[test]
    fn history_maps_to_openai_messages() {
        let cfg = Config::local();
        let h = vec![
            Message::user("열어 줘"),
            Message {
                role: Role::Assistant,
                blocks: vec![
                    Block::Text("네".into()),
                    Block::ToolUse { id: "c1".into(), name: "open_tab".into(), input: json!({"url":"a.com"}) },
                ],
                raw: None,
            },
            Message::tool_results(vec![Block::ToolResult {
                id: "c1".into(),
                content: "열었음".into(),
                is_error: false,
            }]),
        ];
        let tools = [Tool { name: "open_tab".into(), description: "d".into(), schema: json!({"type":"object"}) }];
        let b = request_body(&cfg, "sys", &tools, &h);
        let m = &b["messages"];
        assert_eq!(m[0], json!({"role":"system","content":"sys"}));
        assert_eq!(m[1], json!({"role":"user","content":"열어 줘"}));
        assert_eq!(m[2]["tool_calls"][0]["function"]["arguments"], "{\"url\":\"a.com\"}");
        assert_eq!(m[3], json!({"role":"tool","tool_call_id":"c1","content":"열었음"}));
        assert_eq!(b["tools"][0]["function"]["name"], "open_tab");
    }

    const STREAM: &str = concat!(
        "data: {\"model\":\"llama3.2\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"안녕\"}}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_a\",\"type\":\"function\",\"function\":{\"name\":\"navigate\",\"arguments\":\"{\\\"url\\\":\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"b.com\\\"}\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: [DONE]\n\n",
    );

    #[test]
    fn stream_collects_text_and_calls() {
        let mut sse = Sse::default();
        let mut acc = Acc::default();
        let mut text = String::new();
        for b in STREAM.as_bytes().chunks(5) {
            for ev in sse.push(b) {
                acc.feed(&ev, &mut |e| {
                    if let Event::Text(t) = e {
                        text.push_str(&t)
                    }
                })
                .unwrap();
            }
        }
        let r = acc.finish("x").unwrap();
        assert_eq!(text, "안녕");
        assert_eq!(r.model, "llama3.2");
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(r.message.tool_uses().collect::<Vec<_>>(), vec![("call_a", "navigate", &json!({"url":"b.com"}))]);
    }

    #[test]
    fn ollama_object_arguments_and_missing_ids() {
        let s = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"function\":{\"name\":\"read_page\",\"arguments\":{}}}]},\"finish_reason\":\"stop\"}]}\n\n";
        let mut sse = Sse::default();
        let mut acc = Acc::default();
        for ev in sse.push(s.as_bytes()) {
            acc.feed(&ev, &mut |_| {}).unwrap();
        }
        let r = acc.finish("x").unwrap();
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(r.message.tool_uses().collect::<Vec<_>>(), vec![("call_0", "read_page", &json!({}))]);
    }

    #[test]
    fn local_server_without_key_end_to_end() {
        let (base, h) = crate::tests::mock("200 OK", STREAM.into());
        let mut cfg = Config::local();
        cfg.base_url = format!("{base}/v1");
        let r = crate::chat(&cfg, None, "", &[], &[Message::user("hi")], Arc::default(), |_| {}).unwrap();
        assert_eq!(r.message.text(), "안녕");
        let (head, _) = h.join().unwrap();
        assert!(head.starts_with("POST /v1/chat/completions "));
        assert!(!head.to_lowercase().contains("authorization"));
    }
}
