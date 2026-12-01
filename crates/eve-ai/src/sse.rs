//! Server-Sent Events 해석. 받은 조각을 차례로 넣으면 완성된 이벤트를 돌려준다.

#[derive(Default)]
pub struct Sse {
    buf: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// `event:` 줄 (없으면 빈 글)
    pub name: String,
    /// `data:` 줄들을 `\n`으로 이은 것
    pub data: String,
}

impl Sse {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Event> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        // 이벤트는 빈 줄로 끝난다 (\n\n 또는 \r\n\r\n)
        while let Some((end, skip)) = find_blank(&self.buf) {
            let raw: Vec<u8> = self.buf.drain(..end + skip).take(end).collect();
            if let Some(ev) = parse(&String::from_utf8_lossy(&raw)) {
                out.push(ev);
            }
        }
        out
    }
}

fn find_blank(b: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'\n' && b[i + 1] == b'\n' {
            return Some((i, 2));
        }
        if i + 3 < b.len() && &b[i..i + 4] == b"\r\n\r\n" {
            return Some((i, 4));
        }
        i += 1;
    }
    None
}

fn parse(block: &str) -> Option<Event> {
    let mut name = String::new();
    let mut data: Vec<&str> = Vec::new();
    for line in block.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with(':') {
            continue; // 주석 (keep-alive)
        }
        let (k, v) = line.split_once(':').unwrap_or((line, ""));
        let v = v.strip_prefix(' ').unwrap_or(v);
        match k {
            "event" => name = v.to_string(),
            "data" => data.push(v),
            _ => {}
        }
    }
    if name.is_empty() && data.is_empty() {
        return None;
    }
    Some(Event { name, data: data.join("\n") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_across_chunks() {
        let mut s = Sse::default();
        assert!(s.push(b"event: a\ndata: {\"x\"").is_empty());
        let ev = s.push(b":1}\n\nevent: b\r\ndata: 2\r\n\r\n: ping\n\ndata: [DONE]\n\n");
        assert_eq!(
            ev,
            vec![
                Event { name: "a".into(), data: "{\"x\":1}".into() },
                Event { name: "b".into(), data: "2".into() },
                Event { name: String::new(), data: "[DONE]".into() },
            ]
        );
    }

    #[test]
    fn multi_line_data_and_korean_split_mid_char() {
        let mut s = Sse::default();
        let bytes = "data: 안녕\ndata: 하세요\n\n".as_bytes();
        let (a, b) = bytes.split_at(8); // '안'의 중간에서 자른다
        assert!(s.push(a).is_empty());
        assert_eq!(s.push(b), vec![Event { name: String::new(), data: "안녕\n하세요".into() }]);
    }
}
