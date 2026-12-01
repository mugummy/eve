//! Eve의 HTTP 클라이언트 (필터 목록 받기, AI API 스트리밍).
//!
//! Servo가 이미 쓰는 hyper·rustls를 같은 설정으로 써서 새로 들어오는 의존성이 거의 없다.
//! 함수는 모두 끝날 때까지 기다리므로 백그라운드 스레드에서 부른다.
//!
//! - 인증서: OS 인증서 저장소(`SSL_CERT_FILE` 포함)를 먼저 쓰고, 없으면 내장 루트 인증서
//! - 프록시: `HTTPS_PROXY`/`HTTP_PROXY`가 있으면 그 프록시로 터널(CONNECT)을 연다. `NO_PROXY`와
//!   localhost는 프록시를 거치지 않는다
//! - `http://`는 로컬 LLM 서버(Ollama 등)를 위해 허용한다

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::rt::{Read, Write};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::proxy::Tunnel;
use hyper_util::client::legacy::connect::{Connection, HttpConnector};
use hyper_util::rt::TokioExecutor;
use tower_service::Service;

/// 한 번에 받는 글의 최대 크기 (필터 목록은 수 MB)
const MAX_BYTES: usize = 32 * 1024 * 1024;
/// 취소 여부를 이 간격으로 확인한다
const POLL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    /// 사용자가 멈췄다
    Cancelled,
    /// 시간 안에 응답이 없었다
    Timeout,
    /// 서버가 오류 상태를 돌려줬다 (본문은 오류 설명일 때가 많다)
    Status { status: u16, body: String },
    /// 그 밖의 오류 (주소, 연결, TLS…)
    Other(String),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NetError::Cancelled => write!(f, "멈췄습니다"),
            NetError::Timeout => write!(f, "시간 초과"),
            NetError::Status { status, body } => {
                let b: String = body.chars().take(300).collect();
                write!(f, "HTTP {status}: {b}")
            }
            NetError::Other(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for NetError {}

/// 요청 하나
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: Vec<(&'a str, String)>,
    pub body: Vec<u8>,
    /// 연결부터 첫 응답까지, 그리고 받는 도중 조용한 시간의 최대 길이
    pub timeout: Duration,
    /// `true`가 되면 바로 끊는다
    pub cancel: Option<Arc<AtomicBool>>,
}

impl<'a> Request<'a> {
    pub fn get(url: &'a str, timeout: Duration) -> Self {
        Request { method: "GET", url, headers: Vec::new(), body: Vec::new(), timeout, cancel: None }
    }

    pub fn post_json(url: &'a str, body: Vec<u8>, timeout: Duration) -> Self {
        Request {
            method: "POST",
            url,
            headers: vec![("content-type", "application/json".into())],
            body,
            timeout,
            cancel: None,
        }
    }

    pub fn header(mut self, k: &'a str, v: impl Into<String>) -> Self {
        self.headers.push((k, v.into()));
        self
    }

    pub fn cancel(mut self, flag: Arc<AtomicBool>) -> Self {
        self.cancel = Some(flag);
        self
    }
}

/// 글 하나를 GET으로 받는다
pub fn get(url: &str, timeout: Duration) -> Result<String, NetError> {
    let mut buf = Vec::new();
    send(Request::get(url, timeout), |chunk| {
        buf.extend_from_slice(chunk);
        buf.len() <= MAX_BYTES
    })?;
    if buf.len() > MAX_BYTES {
        return Err(NetError::Other(format!("{url}: 너무 큽니다")));
    }
    String::from_utf8(buf).map_err(|_| NetError::Other(format!("{url}: UTF-8이 아닙니다")))
}

/// 파일 하나를 GET으로 받는다 (`max` 바이트까지). 넘겨주기(redirect)를 따라간다
pub fn get_bytes(url: &str, timeout: Duration, max: usize) -> Result<Vec<u8>, NetError> {
    let mut buf = Vec::new();
    send(Request::get(url, timeout), |chunk| {
        buf.extend_from_slice(chunk);
        buf.len() <= max
    })?;
    if buf.len() > max {
        return Err(NetError::Other(format!("{url}: 너무 큽니다")));
    }
    Ok(buf)
}

/// 요청을 보내고 응답 본문을 받는 대로 `on_chunk`에 넘긴다 (스트리밍).
/// `on_chunk`가 `false`를 돌려주면 받기를 그만둔다. 성공 상태가 아니면 본문을 모아 [`NetError::Status`]로 돌려준다.
/// GET은 넘겨주기(301·302·303·307·308)를 5번까지 따라간다 (GitHub 릴리스 파일은 다른 서버로 넘겨준다)
pub fn send(req: Request, mut on_chunk: impl FnMut(&[u8]) -> bool) -> Result<(), NetError> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| NetError::Other(e.to_string()))?;
    let mut url = req.url.to_string();
    for _ in 0..6 {
        let hop = Request {
            method: req.method,
            url: &url,
            headers: req.headers.clone(),
            body: req.body.clone(),
            timeout: req.timeout,
            cancel: req.cancel.clone(),
        };
        match rt.block_on(run(hop, &mut on_chunk))? {
            None => return Ok(()),
            Some(next) if req.method == "GET" => url = resolve(&url, &next),
            Some(_) => return Err(NetError::Other(format!("{url}: 다른 주소로 넘겨줬습니다"))),
        }
    }
    Err(NetError::Other(format!("{url}: 넘겨주기가 너무 많습니다")))
}

/// 넘겨주기 주소(상대 주소일 수 있다) → 절대 주소
fn resolve(base: &str, loc: &str) -> String {
    if loc.starts_with("http://") || loc.starts_with("https://") {
        return loc.to_string();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    let host = rest.split('/').next().unwrap_or("");
    if let Some(p) = loc.strip_prefix('/') {
        format!("{scheme}://{host}/{p}")
    } else {
        let dir = base.rsplit_once('/').map(|(d, _)| d).unwrap_or(base);
        format!("{dir}/{loc}")
    }
}

fn tls_config() -> Result<rustls::ClientConfig, NetError> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    let (added, _) = roots.add_parsable_certificates(native.certs);
    if added == 0 {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| NetError::Other(format!("TLS: {e}")))?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

/// 이 호스트에 프록시를 쓸지 (`NO_PROXY`: 쉼표로 나눈 호스트·도메인 끝부분, `*`는 전부. localhost는 늘 직접)
pub fn proxy_for(host: &str, proxy: Option<&str>, no_proxy: Option<&str>) -> Option<String> {
    let proxy = proxy?.trim();
    if proxy.is_empty() || is_local(host) {
        return None;
    }
    let skip = no_proxy
        .unwrap_or("")
        .split(',')
        .map(|s| s.trim().trim_start_matches('.'))
        .any(|n| !n.is_empty() && (n == "*" || host == n || host.ends_with(&format!(".{n}"))));
    if skip { None } else { Some(proxy.to_string()) }
}

fn is_local(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    h == "localhost" || h.ends_with(".localhost") || h == "::1" || h.starts_with("127.")
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().or_else(|| std::env::var(k.to_lowercase()).ok()).filter(|v| !v.is_empty())
}

fn cancelled(req: &Request) -> bool {
    req.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
}

/// 한 번 요청한다. 넘겨주기 응답이면 `Some(넘겨줄 주소)`
async fn run(req: Request<'_>, on_chunk: impl FnMut(&[u8]) -> bool) -> Result<Option<String>, NetError> {
    let uri: hyper::Uri = req.url.parse().map_err(|e| NetError::Other(format!("주소: {e}")))?;
    let host = uri.host().unwrap_or("").to_string();
    let proxy_var = if uri.scheme_str() == Some("http") { "HTTP_PROXY" } else { "HTTPS_PROXY" };
    let tls = tls_config()?;
    let mut http = HttpConnector::new();
    http.enforce_http(false);
    match proxy_for(&host, env(proxy_var).as_deref(), env("NO_PROXY").as_deref()) {
        Some(p) => {
            let proxy: hyper::Uri = p.parse().map_err(|e| NetError::Other(format!("프록시 주소: {e}")))?;
            let tunnel = Tunnel::new(proxy, http);
            let c = hyper_rustls::HttpsConnectorBuilder::new()
                .with_tls_config(tls)
                .https_or_http()
                .enable_http1()
                .wrap_connector(tunnel);
            request(c, uri, req, on_chunk).await
        }
        None => {
            let c = hyper_rustls::HttpsConnectorBuilder::new()
                .with_tls_config(tls)
                .https_or_http()
                .enable_http1()
                .wrap_connector(http);
            request(c, uri, req, on_chunk).await
        }
    }
}

async fn request<C>(
    connector: C,
    uri: hyper::Uri,
    req: Request<'_>,
    mut on_chunk: impl FnMut(&[u8]) -> bool,
) -> Result<Option<String>, NetError>
where
    C: Service<hyper::Uri> + Clone + Send + Sync + 'static,
    C::Response: Read + Write + Connection + Unpin + Send + 'static,
    C::Future: Send + Unpin + 'static,
    C::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let client: Client<C, Full<Bytes>> = Client::builder(TokioExecutor::new()).build(connector);
    let mut b = hyper::Request::builder().method(req.method).uri(uri).header("user-agent", "Eve-Browser");
    for (k, v) in &req.headers {
        b = b.header(*k, v.as_str());
    }
    let http_req = b.body(Full::new(Bytes::from(req.body.clone()))).map_err(|e| NetError::Other(e.to_string()))?;

    // 연결·첫 응답: 취소를 확인하며 기다린다
    let start = Instant::now();
    let fut = client.request(http_req);
    tokio::pin!(fut);
    let resp = loop {
        if cancelled(&req) {
            return Err(NetError::Cancelled);
        }
        match tokio::time::timeout(POLL, &mut fut).await {
            Ok(r) => break r.map_err(|e| NetError::Other(format!("연결: {}", describe(&e))))?,
            Err(_) if start.elapsed() > req.timeout => return Err(NetError::Timeout),
            Err(_) => {}
        }
    };
    let status = resp.status();
    if status.is_redirection()
        && let Some(loc) = resp.headers().get("location").and_then(|v| v.to_str().ok())
    {
        return Ok(Some(loc.to_string()));
    }
    let mut body: Incoming = resp.into_body();
    if !status.is_success() {
        let mut text = Vec::new();
        let _ = read_body(&mut body, &req, |c| {
            text.extend_from_slice(c);
            text.len() < 64 * 1024
        })
        .await;
        return Err(NetError::Status { status: status.as_u16(), body: String::from_utf8_lossy(&text).into_owned() });
    }
    read_body(&mut body, &req, &mut on_chunk).await.map(|_| None)
}

async fn read_body(
    body: &mut Incoming,
    req: &Request<'_>,
    mut on_chunk: impl FnMut(&[u8]) -> bool,
) -> Result<(), NetError> {
    let mut last = Instant::now();
    loop {
        if cancelled(req) {
            return Err(NetError::Cancelled);
        }
        match tokio::time::timeout(POLL, body.frame()).await {
            Err(_) if last.elapsed() > req.timeout => return Err(NetError::Timeout),
            Err(_) => {}
            Ok(None) => return Ok(()),
            Ok(Some(Err(e))) => return Err(NetError::Other(format!("받기: {e}"))),
            Ok(Some(Ok(frame))) => {
                last = Instant::now();
                if let Some(d) = frame.data_ref()
                    && !on_chunk(d)
                {
                    return Ok(());
                }
            }
        }
    }
}

/// hyper 오류의 원인까지 한 줄로
fn describe(e: &dyn std::error::Error) -> String {
    let mut s = e.to_string();
    let mut src = e.source();
    while let Some(x) = src {
        s.push_str(": ");
        s.push_str(&x.to_string());
        src = x.source();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read as _, Write as _};
    use std::net::TcpListener;

    #[test]
    fn no_proxy_rules() {
        let p = Some("http://127.0.0.1:3128");
        assert_eq!(proxy_for("easylist.to", p, None).as_deref(), p);
        assert_eq!(proxy_for("easylist.to", p, Some("localhost,.easylist.to")), None);
        assert_eq!(proxy_for("a.easylist.to", p, Some("easylist.to")), None);
        assert_eq!(proxy_for("noteasylist.to", p, Some("easylist.to")).as_deref(), p);
        assert_eq!(proxy_for("x", p, Some("*")), None);
        assert_eq!(proxy_for("x", None, None), None);
        // 로컬 LLM 서버는 프록시를 거치지 않는다
        assert_eq!(proxy_for("localhost", p, None), None);
        assert_eq!(proxy_for("127.0.0.1", p, None), None);
        assert_eq!(proxy_for("[::1]", p, None), None);
    }

    /// 요청 하나를 받아 정해진 응답을 조각조각 보내는 흉내 서버. 받은 요청(머리+본문)을 돌려준다
    fn mock(status: &str, chunks: Vec<&'static str>, delay: Duration) -> (String, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let status = status.to_string();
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
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            let mut s = s;
            let _ = write!(s, "HTTP/1.1 {status}\r\ntransfer-encoding: chunked\r\ncontent-type: text/plain\r\n\r\n");
            for c in chunks {
                let _ = write!(s, "{:x}\r\n{c}\r\n", c.len());
                let _ = s.flush();
                std::thread::sleep(delay);
            }
            let _ = write!(s, "0\r\n\r\n");
            head + &String::from_utf8_lossy(&body)
        });
        (format!("http://{addr}/v1/x"), h)
    }

    #[test]
    fn posts_and_streams_chunks() {
        let (url, h) = mock("200 OK", vec!["data: a\n\n", "data: b\n\n"], Duration::from_millis(30));
        let mut got = Vec::new();
        let req = Request::post_json(&url, b"{\"hi\":1}".to_vec(), Duration::from_secs(5)).header("x-api-key", "k");
        send(req, |c| {
            got.push(String::from_utf8_lossy(c).into_owned());
            true
        })
        .unwrap();
        assert_eq!(got.concat(), "data: a\n\ndata: b\n\n");
        let seen = h.join().unwrap();
        assert!(seen.starts_with("POST /v1/x HTTP/1.1"));
        assert!(seen.to_lowercase().contains("x-api-key: k"));
        assert!(seen.ends_with("{\"hi\":1}"));
    }

    #[test]
    fn redirects_are_followed_for_get() {
        // 첫 서버는 두 번째 서버로 넘겨준다
        let (url2, h2) = mock("200 OK", vec!["final"], Duration::ZERO);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let target = url2.clone();
        let h1 = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            let mut s = s;
            let _ = write!(s, "HTTP/1.1 302 Found\r\nlocation: {target}\r\ncontent-length: 0\r\n\r\n");
        });
        let got = get_bytes(&format!("http://{addr}/start"), Duration::from_secs(5), 100).unwrap();
        assert_eq!(got, b"final");
        h1.join().unwrap();
        h2.join().unwrap();
        assert_eq!(resolve("https://a.com/x/y", "/z"), "https://a.com/z");
        assert_eq!(resolve("https://a.com/x/y", "z"), "https://a.com/x/z");
        assert_eq!(resolve("https://a.com/x", "https://b.com/q"), "https://b.com/q");
    }

    #[test]
    fn error_status_keeps_body() {
        let (url, h) = mock("401 Unauthorized", vec!["{\"error\":\"bad key\"}"], Duration::ZERO);
        let err = send(Request::get(&url, Duration::from_secs(5)), |_| true).unwrap_err();
        assert_eq!(err, NetError::Status { status: 401, body: "{\"error\":\"bad key\"}".into() });
        h.join().unwrap();
    }

    #[test]
    fn cancel_stops_a_slow_stream() {
        let (url, _h) = mock("200 OK", vec!["a", "b", "c", "d", "e"], Duration::from_millis(400));
        let flag = Arc::new(AtomicBool::new(false));
        let f2 = flag.clone();
        let t = Instant::now();
        let err = send(Request::get(&url, Duration::from_secs(10)).cancel(flag), move |_| {
            f2.store(true, Ordering::Relaxed);
            true
        })
        .unwrap_err();
        assert_eq!(err, NetError::Cancelled);
        assert!(t.elapsed() < Duration::from_secs(1));
    }
}
