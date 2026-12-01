//! 스크립트 실행: DevTools 프로토콜의 `Runtime.evaluate`로 브라우저 프로세스에서 바로 결과를 받는다
//! (렌더러 쪽 코드가 필요 없다). Promise는 끝날 때까지 기다리고, 결과는 JSON 값으로.

use std::sync::{Arc, Mutex};

use cef::*;

use super::Shared;
use crate::api::{EvalTicket, PageId};

/// 보낼 DevTools 메시지. 메시지 번호 = 티켓 번호
pub(crate) fn request(t: EvalTicket, js: &str) -> String {
    serde_json::json!({
        "id": t.0,
        "method": "Runtime.evaluate",
        "params": { "expression": js, "returnByValue": true, "awaitPromise": true, "userGesture": true },
    })
    .to_string()
}

/// `Runtime.evaluate`의 결과(JSON)를 값 또는 오류 문구로
pub(crate) fn parse_result(success: bool, body: &[u8]) -> Result<serde_json::Value, String> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|e| format!("결과를 읽지 못했습니다: {e}"))?;
    if !success {
        return Err(v.get("message").and_then(|m| m.as_str()).unwrap_or("실행하지 못했습니다").to_string());
    }
    if let Some(ex) = v.get("exceptionDetails") {
        let msg = ex
            .pointer("/exception/description")
            .and_then(|d| d.as_str())
            .or_else(|| ex.get("text").and_then(|t| t.as_str()))
            .unwrap_or("스크립트 오류");
        return Err(msg.to_string());
    }
    Ok(v.pointer("/result/value").cloned().unwrap_or(serde_json::Value::Null))
}

wrap_dev_tools_message_observer! {
    struct Observer {
        page: PageId,
        shared: Arc<Mutex<Shared>>,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            message_id: ::std::os::raw::c_int,
            success: ::std::os::raw::c_int,
            result: Option<&[u8]>,
        ) {
            let _ = self.page;
            let mut s = self.shared.lock().unwrap();
            if let Some(t) = s.pending.remove(&message_id) {
                let r = parse_result(success == 1, result.unwrap_or(b"{}"));
                s.evals.push((t, r));
            }
        }
    }
}

pub(crate) fn observer(page: PageId, shared: Arc<Mutex<Shared>>) -> DevToolsMessageObserver {
    Observer::new(page, shared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_is_returned() {
        assert_eq!(parse_result(true, br#"{"result":{"type":"number","value":3}}"#), Ok(serde_json::json!(3)));
    }

    #[test]
    fn undefined_is_null() {
        assert_eq!(parse_result(true, br#"{"result":{"type":"undefined"}}"#), Ok(serde_json::Value::Null));
    }

    #[test]
    fn exception_is_err() {
        let r = parse_result(
            true,
            br#"{"result":{},"exceptionDetails":{"exception":{"description":"Error: eve-boom\n at x"}}}"#,
        );
        assert!(matches!(r, Err(m) if m.contains("eve-boom")));
    }

    #[test]
    fn request_has_ticket_id() {
        let v: serde_json::Value = serde_json::from_str(&request(EvalTicket(7), "1+1")).unwrap();
        assert_eq!(v["id"], 7);
        assert_eq!(v["params"]["awaitPromise"], true);
    }
}
