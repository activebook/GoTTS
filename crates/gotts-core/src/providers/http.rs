//! Shared HTTP plumbing for adapters (`docs/03-providers.md` §4, `docs/02-architecture.md` §8).
//!
//! - One TLS story for the whole app: rustls + the OS trust store, crypto provider
//!   installed once ([`install_crypto_provider`]).
//! - One status → [`ProviderError`] mapping ([`map_status`]), one error-body reader
//!   (≤ 4 KB, control characters stripped, ≤ 300 chars).
//! - Proxy resolution for adapters that cannot use `reqwest` (Edge's WebSocket).

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::RETRY_AFTER;
use reqwest::{Client, Response, StatusCode};

use crate::error::{AppError, ProviderError};
use crate::settings::{ProxyMode, ProxySettings};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// Error bodies are read up to this many bytes, then truncated to 300 chars for `detail`.
const MAX_ERROR_BODY: usize = 4 * 1024;
const MAX_DETAIL_CHARS: usize = 300;

/// `GoTTS/<core version> (<os>; tauri)`. Edge uses its own browser UA instead.
pub fn user_agent() -> String {
    format!(
        "GoTTS/{} ({}; tauri)",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS
    )
}

/// Install the process-wide rustls crypto provider.
///
/// `reqwest` is built with `rustls-no-provider`, so **every** TLS path (HTTP and the Edge
/// WebSocket) depends on this having run. It is idempotent and called from
/// [`build_client`] and from the WebSocket connector, so no call site can forget it.
// `ring` is deprecated in rustls 0.23 only because it lacks post-quantum key exchange; we
// keep it deliberately (no C toolchain, no `aws-lc-rs` build) — see docs/02-architecture.md.
#[allow(deprecated)]
pub fn install_crypto_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // `install_default` fails when another provider is already installed — fine.
        if rustls::crypto::ring::default_provider()
            .install_default()
            .is_err()
        {
            tracing::debug!("a rustls crypto provider was already installed");
        }
    });
}

/// Build the shared client from the proxy settings.
pub fn build_client(proxy: &ProxySettings) -> Result<Client, AppError> {
    install_crypto_provider();

    let mut builder = Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .user_agent(user_agent());

    builder = match proxy.mode {
        // `system-proxy` feature: OS proxy + env vars, which is what macOS users expect
        // (Clash and friends set the system proxy).
        ProxyMode::System => builder,
        ProxyMode::Manual => {
            let url = proxy.url.as_deref().unwrap_or_default().trim();
            if url.is_empty() {
                return Err(AppError::unsupported(
                    "Manual proxy mode needs a proxy URL.",
                ));
            }
            let proxy = reqwest::Proxy::all(url)
                .map_err(|err| AppError::unsupported(format!("Invalid proxy URL: {err}")))?;
            builder.proxy(proxy)
        }
        ProxyMode::Off => builder.no_proxy(),
    };

    builder
        .build()
        .map_err(|err| AppError::local(format!("could not build the HTTP client: {err}")))
}

/// Proxy URL for adapters that bypass `reqwest` (Edge's WebSocket).
pub fn effective_proxy_url(proxy: &ProxySettings) -> Option<String> {
    match proxy.mode {
        ProxyMode::Off => None,
        ProxyMode::Manual => proxy
            .url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .map(str::to_string),
        ProxyMode::System => system_proxy_url(),
    }
}

/// HTTP(S) proxy for "system" mode: environment first, then macOS system settings.
///
/// Resolved once per process. Returns `None` when no HTTP proxy is configured — a
/// SOCKS-only system proxy is deliberately ignored here (the Edge connector speaks
/// HTTP `CONNECT`; `reqwest` still handles SOCKS for the HTTP providers).
pub fn system_proxy_url() -> Option<String> {
    static CACHE: OnceLock<Option<String>> = OnceLock::new();
    CACHE
        .get_or_init(|| env_proxy_url().or_else(macos_system_proxy_url))
        .clone()
}

fn env_proxy_url() -> Option<String> {
    for key in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] {
        if let Ok(value) = std::env::var(key) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn macos_system_proxy_url() -> Option<String> {
    let output = std::process::Command::new("/usr/sbin/scutil")
        .arg("--proxy")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_scutil_proxy(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(not(target_os = "macos"))]
fn macos_system_proxy_url() -> Option<String> {
    None
}

/// Parse `scutil --proxy` output into an `http://host:port` proxy URL.
///
/// Prefers HTTPS, then HTTP. SOCKS is ignored on purpose (see [`system_proxy_url`]).
pub fn parse_scutil_proxy(text: &str) -> Option<String> {
    let mut values: HashMap<String, String> = HashMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once(':') {
            values.insert(key.trim().to_string(), value.trim().to_string());
        }
    }

    for (enable, host, port) in [
        ("HTTPSEnable", "HTTPSProxy", "HTTPSPort"),
        ("HTTPEnable", "HTTPProxy", "HTTPPort"),
    ] {
        if values.get(enable).map(String::as_str) != Some("1") {
            continue;
        }
        let Some(host) = values.get(host).filter(|host| !host.is_empty()) else {
            continue;
        };
        let port = values
            .get(port)
            .and_then(|port| port.parse::<u16>().ok())
            .unwrap_or(8080);
        return Some(format!("http://{host}:{port}"));
    }
    None
}

/// `Retry-After` in milliseconds (seconds form only; HTTP-date form is ignored).
pub fn retry_after_ms(response: &Response) -> Option<u64> {
    let raw = response.headers().get(RETRY_AFTER)?.to_str().ok()?;
    raw.trim().parse::<u64>().ok().map(|seconds| seconds * 1000)
}

/// Read at most 4 KB of an error body, strip control characters, truncate to 300 chars.
pub async fn read_error_body(response: Response) -> String {
    let mut bytes: Vec<u8> = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        match chunk {
            Ok(chunk) => {
                bytes.extend_from_slice(&chunk);
                if bytes.len() >= MAX_ERROR_BODY {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    truncate_detail(&String::from_utf8_lossy(&bytes))
}

/// Turn a failed response into the adapter error.
pub async fn error_from_response(response: Response) -> ProviderError {
    let status = response.status();
    let retry_after = retry_after_ms(&response);
    let body = read_error_body(response).await;
    map_status(status, &body, retry_after)
}

/// The single status → [`ProviderError`] mapping (`docs/03-providers.md` §4).
pub fn map_status(status: StatusCode, body: &str, retry_after_ms: Option<u64>) -> ProviderError {
    match status.as_u16() {
        401 | 403 => ProviderError::Auth,
        402 => ProviderError::Quota,
        408 => ProviderError::Timeout,
        429 => ProviderError::RateLimited { retry_after_ms },
        404 if body.to_ascii_lowercase().contains("voice") => {
            ProviderError::InvalidVoice(truncate_detail(body))
        }
        _ => ProviderError::Upstream {
            status: status.as_u16(),
            body: truncate_detail(body),
        },
    }
}

/// `reqwest` failures: timeouts become `Timeout`, everything else `Network`.
pub fn network_error(err: &reqwest::Error) -> ProviderError {
    if err.is_timeout() {
        ProviderError::Timeout
    } else {
        ProviderError::Network(err.to_string())
    }
}

/// Strip control characters and truncate to 300 chars (never a secret — error bodies only).
pub fn truncate_detail(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= MAX_DETAIL_CHARS {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(MAX_DETAIL_CHARS).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_mapping_matches_the_documented_table() {
        assert!(matches!(
            map_status(StatusCode::UNAUTHORIZED, "", None),
            ProviderError::Auth
        ));
        assert!(matches!(
            map_status(StatusCode::FORBIDDEN, "", None),
            ProviderError::Auth
        ));
        assert!(matches!(
            map_status(StatusCode::PAYMENT_REQUIRED, "", None),
            ProviderError::Quota
        ));
        assert!(matches!(
            map_status(StatusCode::REQUEST_TIMEOUT, "", None),
            ProviderError::Timeout
        ));
        assert!(matches!(
            map_status(StatusCode::TOO_MANY_REQUESTS, "", Some(2000)),
            ProviderError::RateLimited {
                retry_after_ms: Some(2000)
            }
        ));
        assert!(matches!(
            map_status(StatusCode::NOT_FOUND, "unknown voice id", None),
            ProviderError::InvalidVoice(_)
        ));
        assert!(matches!(
            map_status(StatusCode::NOT_FOUND, "no such endpoint", None),
            ProviderError::Upstream { status: 404, .. }
        ));
        assert!(matches!(
            map_status(StatusCode::INTERNAL_SERVER_ERROR, "boom", None),
            ProviderError::Upstream { status: 500, .. }
        ));
    }

    #[test]
    fn upstream_retryability_follows_the_status() {
        let server_error = map_status(StatusCode::BAD_GATEWAY, "", None);
        assert!(server_error.is_retryable());
        let client_error = map_status(StatusCode::BAD_REQUEST, "", None);
        assert!(!client_error.is_retryable());
    }

    #[test]
    fn details_are_truncated_and_stripped() {
        let raw = format!("a\u{0}b{}", "x".repeat(500));
        let detail = truncate_detail(&raw);
        assert!(!detail.contains('\u{0}'));
        assert_eq!(detail.chars().count(), MAX_DETAIL_CHARS + 1);
        assert!(detail.ends_with('…'));
    }

    #[test]
    fn scutil_output_is_parsed() {
        let sample = r#"<dictionary> {
  ExceptionsList : <array> {
    0 : *.local
  }
  FTPPassive : 1
  HTTPEnable : 1
  HTTPPort : 7890
  HTTPProxy : 127.0.0.1
  HTTPSEnable : 1
  HTTPSPort : 7891
  HTTPSProxy : 127.0.0.2
  SOCKSEnable : 1
  SOCKSPort : 1080
  SOCKSProxy : 127.0.0.3
}"#;
        assert_eq!(
            parse_scutil_proxy(sample).as_deref(),
            Some("http://127.0.0.2:7891"),
            "HTTPS wins over HTTP and SOCKS"
        );

        let http_only = "  HTTPEnable : 1\n  HTTPPort : 8080\n  HTTPProxy : proxy.local\n";
        assert_eq!(
            parse_scutil_proxy(http_only).as_deref(),
            Some("http://proxy.local:8080")
        );

        let disabled = "  HTTPEnable : 0\n  HTTPProxy : 127.0.0.1\n  HTTPPort : 7890\n";
        assert_eq!(parse_scutil_proxy(disabled), None);

        let socks_only = "  SOCKSEnable : 1\n  SOCKSProxy : 127.0.0.1\n  SOCKSPort : 1080\n";
        assert_eq!(
            parse_scutil_proxy(socks_only),
            None,
            "SOCKS is not used for WS"
        );
    }

    #[test]
    fn manual_proxy_requires_a_url() {
        let err = build_client(&ProxySettings {
            mode: ProxyMode::Manual,
            url: Some("  ".into()),
        })
        .unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Unsupported);
    }

    #[test]
    fn clients_build_for_every_proxy_mode() {
        for mode in [ProxyMode::System, ProxyMode::Off] {
            assert!(build_client(&ProxySettings { mode, url: None }).is_ok());
        }
        assert!(
            build_client(&ProxySettings {
                mode: ProxyMode::Manual,
                url: Some("http://127.0.0.1:7890".into()),
            })
            .is_ok()
        );
    }

    #[test]
    fn effective_proxy_url_follows_the_mode() {
        assert_eq!(
            effective_proxy_url(&ProxySettings {
                mode: ProxyMode::Manual,
                url: Some(" http://127.0.0.1:7890 ".into()),
            })
            .as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            effective_proxy_url(&ProxySettings {
                mode: ProxyMode::Off,
                url: Some("http://127.0.0.1:7890".into()),
            }),
            None
        );
    }
}

/// A loopback HTTP server for adapter tests: answers a script of responses in order and
/// records every request it saw. Test-only — no network, no ports left open.
#[cfg(test)]
pub(crate) mod mock {
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::task::JoinHandle;

    #[derive(Debug, Clone)]
    pub struct Captured {
        pub method: String,
        pub path: String,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    impl Captured {
        pub fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
        }

        pub fn json(&self) -> serde_json::Value {
            serde_json::from_slice(&self.body).unwrap()
        }
    }

    #[derive(Debug, Clone)]
    pub struct Reply {
        pub status: u16,
        pub content_type: String,
        pub body: Vec<u8>,
    }

    impl Reply {
        pub fn json(status: u16, body: &serde_json::Value) -> Self {
            Self {
                status,
                content_type: "application/json".into(),
                body: body.to_string().into_bytes(),
            }
        }

        pub fn audio(content_type: &str, body: impl Into<Vec<u8>>) -> Self {
            Self {
                status: 200,
                content_type: content_type.into(),
                body: body.into(),
            }
        }

        pub fn text(status: u16, body: &str) -> Self {
            Self {
                status,
                content_type: "text/plain".into(),
                body: body.as_bytes().to_vec(),
            }
        }
    }

    pub struct MockServer {
        pub url: String,
        pub requests: Arc<Mutex<Vec<Captured>>>,
    }

    impl MockServer {
        pub fn requests(&self) -> Vec<Captured> {
            self.requests.lock().unwrap().clone()
        }
    }

    /// Spawn a server on 127.0.0.1 with an ephemeral port. `script(i)` decides the reply
    /// for the i-th request; when it runs out the last reply repeats.
    pub fn spawn(replies: Vec<Reply>, expected: usize) -> (MockServer, JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let handle = tokio::spawn(async move {
            let listener = TcpListener::from_std(listener).unwrap();
            for i in 0..expected {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let captured = read_request(&mut socket).await;
                recorded.lock().unwrap().push(captured);
                let reply = replies
                    .get(i)
                    .or_else(|| replies.last())
                    .cloned()
                    .unwrap_or_else(|| Reply::text(500, "no reply scripted"));
                let head = format!(
                    "HTTP/1.1 {} X\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    reply.status,
                    reply.content_type,
                    reply.body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&reply.body).await;
                let _ = socket.shutdown().await;
            }
        });
        (
            MockServer {
                url: format!("http://{addr}"),
                requests,
            },
            handle,
        )
    }

    async fn read_request(socket: &mut tokio::net::TcpStream) -> Captured {
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end;
        loop {
            let n = socket.read(&mut chunk).await.unwrap_or(0);
            if n == 0 {
                header_end = buf.len();
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = find(&buf, b"\r\n\r\n") {
                header_end = pos + 4;
                break;
            }
        }
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let mut lines = head.lines();
        let request_line = lines.next().unwrap_or_default();
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or_default().to_string();
        let path = parts.next().unwrap_or_default().to_string();
        let mut headers = Vec::new();
        let mut content_length = 0usize;
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                let name = name.trim().to_string();
                let value = value.trim().to_string();
                if name.eq_ignore_ascii_case("content-length") {
                    content_length = value.parse().unwrap_or(0);
                }
                headers.push((name, value));
            }
        }
        while buf.len() < header_end + content_length {
            let n = socket.read(&mut chunk).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let body = buf[header_end..buf.len().min(header_end + content_length)].to_vec();
        Captured {
            method,
            path,
            headers,
            body,
        }
    }

    fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }
}
