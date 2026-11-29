//! HTTPS로 글 하나 받기 (필터 목록용). Servo가 이미 쓰는 hyper·rustls를 같은 설정으로 써서
//! 새로 들어오는 의존성이 거의 없다. 백그라운드 스레드에서 부른다 (끝날 때까지 기다린다).
//!
//! - 인증서: OS 인증서 저장소(`SSL_CERT_FILE` 포함)를 먼저 쓰고, 없으면 내장 루트 인증서
//! - 프록시: `HTTPS_PROXY`/`https_proxy`가 있으면 그 프록시로 터널(CONNECT)을 연다. `NO_PROXY`는 따른다

use std::time::Duration;

use http_body_util::{BodyExt, Empty};
use hyper::body::Bytes;
use hyper::rt::{Read, Write};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::proxy::Tunnel;
use hyper_util::client::legacy::connect::{Connection, HttpConnector};
use hyper_util::rt::TokioExecutor;
use tower_service::Service;

/// 최대 크기 (필터 목록은 수 MB)
const MAX_BYTES: usize = 32 * 1024 * 1024;

pub fn get(url: &str, timeout: Duration) -> Result<String, String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async { tokio::time::timeout(timeout, fetch(url)).await.map_err(|_| format!("시간 초과: {url}"))? })
}

fn tls_config() -> Result<rustls::ClientConfig, String> {
    let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    let (added, _) = roots.add_parsable_certificates(native.certs);
    if added == 0 {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

/// 이 호스트에 프록시를 쓸지 (`NO_PROXY`: 쉼표로 나눈 호스트·도메인 끝부분, `*`는 전부)
pub fn proxy_for(host: &str, proxy: Option<&str>, no_proxy: Option<&str>) -> Option<String> {
    let proxy = proxy?.trim();
    if proxy.is_empty() {
        return None;
    }
    let skip = no_proxy
        .unwrap_or("")
        .split(',')
        .map(|s| s.trim().trim_start_matches('.'))
        .any(|n| !n.is_empty() && (n == "*" || host == n || host.ends_with(&format!(".{n}"))));
    if skip { None } else { Some(proxy.to_string()) }
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().or_else(|| std::env::var(k.to_lowercase()).ok()).filter(|v| !v.is_empty())
}

async fn fetch(url: &str) -> Result<String, String> {
    let uri: hyper::Uri = url.parse().map_err(|e| format!("주소: {e}"))?;
    let host = uri.host().unwrap_or("").to_string();
    let tls = tls_config()?;
    let mut http = HttpConnector::new();
    http.enforce_http(false);
    match proxy_for(&host, env("HTTPS_PROXY").as_deref(), env("NO_PROXY").as_deref()) {
        Some(p) => {
            let proxy: hyper::Uri = p.parse().map_err(|e| format!("프록시 주소: {e}"))?;
            let tunnel = Tunnel::new(proxy, http);
            let https = hyper_rustls::HttpsConnectorBuilder::new()
                .with_tls_config(tls)
                .https_only()
                .enable_http1()
                .wrap_connector(tunnel);
            request(https, uri).await
        }
        None => {
            let https = hyper_rustls::HttpsConnectorBuilder::new()
                .with_tls_config(tls)
                .https_only()
                .enable_http1()
                .wrap_connector(http);
            request(https, uri).await
        }
    }
}

async fn request<C>(connector: C, uri: hyper::Uri) -> Result<String, String>
where
    C: Service<hyper::Uri> + Clone + Send + Sync + 'static,
    C::Response: Read + Write + Connection + Unpin + Send + 'static,
    C::Future: Send + Unpin + 'static,
    C::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let url = uri.to_string();
    let client: Client<C, Empty<Bytes>> = Client::builder(TokioExecutor::new()).build(connector);
    let req = hyper::Request::get(uri)
        .header("user-agent", "Eve-Browser (filter list update)")
        .body(Empty::new())
        .map_err(|e| e.to_string())?;
    let resp = client.request(req).await.map_err(|e| format!("연결: {e:?}"))?;
    if !resp.status().is_success() {
        return Err(format!("{url}: HTTP {}", resp.status()));
    }
    let body = resp.into_body().collect().await.map_err(|e| e.to_string())?.to_bytes();
    if body.len() > MAX_BYTES {
        return Err(format!("{url}: 너무 큽니다 ({} 바이트)", body.len()));
    }
    String::from_utf8(body.to_vec()).map_err(|_| format!("{url}: UTF-8이 아닙니다"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_proxy_rules() {
        let p = Some("http://127.0.0.1:3128");
        assert_eq!(proxy_for("easylist.to", p, None).as_deref(), p);
        assert_eq!(proxy_for("easylist.to", p, Some("localhost,.easylist.to")), None);
        assert_eq!(proxy_for("a.easylist.to", p, Some("easylist.to")), None);
        assert_eq!(proxy_for("noteasylist.to", p, Some("easylist.to")).as_deref(), p);
        assert_eq!(proxy_for("x", p, Some("*")), None);
        assert_eq!(proxy_for("x", None, None), None);
    }
}
