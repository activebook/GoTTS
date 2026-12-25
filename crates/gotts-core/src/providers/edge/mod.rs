//! Microsoft Edge "Read Aloud" adapter — keyless, WebSocket, MP3 (`docs/03-providers.md` §5).
//!
//! One WebSocket per chunk. The protocol itself lives in [`protocol`]; the token in
//! [`token`]; the voice list in [`voices`]. This module owns the I/O: TLS, the optional
//! HTTP `CONNECT` proxy, the handshake (including clock-skew recovery) and the read loop.

mod protocol;
mod token;
mod voices;

use std::sync::Arc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine as _;
use bytes::Bytes;
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::error::Error as WsError;
use tokio_tungstenite::tungstenite::http::header::{
    ACCEPT_ENCODING, ACCEPT_LANGUAGE, CACHE_CONTROL, COOKIE, DATE, ORIGIN, PRAGMA, USER_AGENT,
};
use tokio_tungstenite::tungstenite::http::{HeaderValue, Request, StatusCode};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, client_async_tls_with_config,
    connect_async_tls_with_config,
};

use crate::audio::ChunkEncoding;
use crate::error::ProviderError;
use crate::providers::edge::protocol::{AudioFrameKind, TextFrame};
use crate::providers::http;
use crate::providers::{
    Caps, ChunkRequest, ChunkSink, ProviderContext, ProviderDescriptor, SynthEvent, Tier,
    TtsProvider, Voice,
};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A silent connection must not hang the job forever (`docs/02-architecture.md` §8).
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Microsoft Edge TTS — free, no account, no key.
pub struct EdgeProvider;

impl EdgeProvider {
    pub const ID: &'static str = "edge";
    pub const DEFAULT_VOICE: &'static str = "en-US-AriaNeural";

    pub fn new() -> Self {
        Self
    }
}

impl Default for EdgeProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl TtsProvider for EdgeProvider {
    fn default_voice(&self) -> &str {
        Self::DEFAULT_VOICE
    }

    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: Self::ID.into(),
            name: "Microsoft Edge TTS".into(),
            tier: Tier::Keyless,
            needs_key: false,
            caps: Caps {
                streaming: true,
                speed: true,
                pitch: true,
                word_timings: true,
                max_chars: 3000,
                ..Caps::none()
            },
            note: "Free — no account and no key. Uses Microsoft Edge's online neural voices."
                .into(),
            docs_url: Some("https://github.com/rany2/edge-tts".into()),
        }
    }

    async fn voices(&self, ctx: &ProviderContext) -> Result<Vec<Voice>, ProviderError> {
        // A stale token (clock skew) answers 403 with the server's Date; adopt it once.
        for attempt in 0..2 {
            let response = ctx
                .http
                .get(protocol::voices_url(protocol::now_unix_seconds()))
                .header("user-agent", protocol::USER_AGENT)
                .header("origin", protocol::ORIGIN)
                .header("pragma", "no-cache")
                .header("cache-control", "no-cache")
                .header("accept", "*/*")
                .header("accept-language", protocol::ACCEPT_LANGUAGE)
                .header("sec-ch-ua", protocol::sec_ch_ua())
                .header("sec-ch-ua-mobile", "?0")
                .header("sec-fetch-site", "none")
                .header("sec-fetch-mode", "cors")
                .header("sec-fetch-dest", "empty")
                .header("cookie", format!("muid={};", protocol::muid()))
                .send()
                .await
                .map_err(|err| http::network_error(&err))?;

            if response.status() == reqwest::StatusCode::FORBIDDEN
                && attempt == 0
                && let Some(date) = response
                    .headers()
                    .get(reqwest::header::DATE)
                    .and_then(|value| value.to_str().ok())
                && protocol::adjust_clock_skew_from_server_date(date).is_some()
            {
                continue;
            }

            if !response.status().is_success() {
                return Err(keyless_http_error(response).await);
            }

            let body = response
                .text()
                .await
                .map_err(|err| http::network_error(&err))?;
            return voices::parse_voices(&body);
        }

        Err(ProviderError::Network(
            "Edge kept rejecting the voice-list request (HTTP 403)".into(),
        ))
    }

    async fn synthesize(
        &self,
        ctx: &ProviderContext,
        req: ChunkRequest<'_>,
        sink: &dyn ChunkSink,
    ) -> Result<ChunkEncoding, ProviderError> {
        let mut stream = connect(ctx).await?;

        // The engine builds its assembler from this, so it must come before any audio.
        sink.emit(SynthEvent::Meta {
            encoding: ChunkEncoding::Mp3,
        });

        let now = Utc::now();
        let request_id = protocol::connect_id();
        send_text(&mut stream, &protocol::speech_config_frame(now)).await?;
        let ssml = protocol::build_ssml(req.text, req.voice_id, req.speed, req.pitch_hz);
        send_text(&mut stream, &protocol::ssml_frame(&request_id, now, &ssml)).await?;

        let deadline = Instant::now() + http::REQUEST_TIMEOUT;
        let mut audio_bytes = 0u64;
        let mut turn_ended = false;

        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(ProviderError::Timeout);
            }

            let message =
                match tokio::time::timeout(remaining.min(IDLE_TIMEOUT), stream.next()).await {
                    Err(_) => return Err(ProviderError::Timeout),
                    Ok(None) => break,
                    Ok(Some(Err(err))) => return Err(ws_error(err)),
                    Ok(Some(Ok(message))) => message,
                };

            match message {
                Message::Text(text) => match protocol::parse_text_frame(text.as_str()) {
                    TextFrame::Metadata(body) => {
                        for boundary in protocol::parse_metadata(&body) {
                            sink.emit(SynthEvent::Boundary {
                                text: boundary.text,
                                offset_ms: boundary.offset_ms,
                                duration_ms: boundary.duration_ms,
                                kind: boundary.kind,
                            });
                        }
                    }
                    TextFrame::TurnEnd => {
                        turn_ended = true;
                        break;
                    }
                    TextFrame::Info => {}
                    TextFrame::Unknown(path) => {
                        return Err(ProviderError::Upstream {
                            status: 200,
                            body: format!("unexpected frame path: {path}"),
                        });
                    }
                },
                Message::Binary(data) => {
                    let Some((headers, payload)) = protocol::parse_audio_frame(&data) else {
                        return Err(ProviderError::Upstream {
                            status: 200,
                            body: "truncated audio frame".into(),
                        });
                    };
                    match protocol::classify_audio_frame(headers, payload) {
                        AudioFrameKind::Audio => {
                            audio_bytes += payload.len() as u64;
                            sink.emit(SynthEvent::Audio {
                                bytes: Bytes::copy_from_slice(payload),
                            });
                        }
                        // The service ends a turn with a header-only frame.
                        AudioFrameKind::Empty => {}
                        AudioFrameKind::Unexpected(reason) => {
                            return Err(ProviderError::Upstream {
                                status: 200,
                                body: reason.to_string(),
                            });
                        }
                    }
                }
                Message::Close(frame) => {
                    let (code, reason) = match frame {
                        Some(frame) => (u16::from(frame.code), frame.reason.as_str().to_string()),
                        None => (1005, String::new()),
                    };
                    return Err(protocol::close_error(code, &reason));
                }
                Message::Ping(payload) => {
                    let _ = stream.send(Message::Pong(payload)).await;
                }
                Message::Pong(_) | Message::Frame(_) => {}
            }
        }

        // Best effort: the service may already be gone.
        let _ = stream.close(None).await;

        if !turn_ended {
            // Abnormal close — retryable, exactly like the reference client.
            return Err(ProviderError::Network(
                "Edge closed the stream before turn.end".into(),
            ));
        }
        if audio_bytes == 0 {
            // A turn with no audio is the assembler's "no audio" case (also retryable).
            tracing::debug!("edge turn ended without audio");
        }

        Ok(ChunkEncoding::Mp3)
    }
}

async fn send_text(stream: &mut Ws, frame: &str) -> Result<(), ProviderError> {
    stream
        .send(Message::Text(frame.to_string().into()))
        .await
        .map_err(ws_error)
}

// ── Connection ───────────────────────────────────────────────────────────────

/// Why a connection attempt did not produce a WebSocket.
enum OpenError {
    /// The service answered the upgrade with a non-101 response.
    Rejected {
        status: u16,
        date: Option<String>,
        body: String,
    },
    Other(ProviderError),
}

/// Handshake attempts per connection, and the pause before each retry.
///
/// The first TLS handshakes to this host are routinely dropped by proxies and middleboxes —
/// a plain OpenSSL client through the same proxy failed five times in a row with
/// `UNEXPECTED_EOF_WHILE_READING` before the tunnel started working. Nothing has been sent
/// when the upgrade fails, so retrying here cannot duplicate a synthesis; the engine's
/// chunk-level retry (`docs/05-algorithms.md` §9) still owns everything after the upgrade.
const CONNECT_ATTEMPTS: usize = 3;
const CONNECT_RETRY_DELAYS_MS: [u64; 2] = [250, 750];

/// Open a synthesis connection: bounded retries for pre-upgrade failures, plus one
/// recovery from a clock-skew rejection.
async fn connect(ctx: &ProviderContext) -> Result<Ws, ProviderError> {
    let mut skew_retried = false;
    let mut attempt = 1usize;
    loop {
        let url = protocol::connection_url(protocol::now_unix_seconds(), &protocol::connect_id());
        let request = build_request(&url)?;
        match open(request, ctx).await {
            Ok(stream) => return Ok(stream),
            Err(OpenError::Rejected { status, date, body }) => {
                if status != 403 || skew_retried {
                    return Err(rejected_error(status, &body));
                }
                let Some(date) = date else {
                    return Err(rejected_error(status, &body));
                };
                if protocol::adjust_clock_skew_from_server_date(&date).is_none() {
                    return Err(rejected_error(status, &body));
                }
                skew_retried = true;
            }
            Err(OpenError::Other(err)) => {
                if attempt >= CONNECT_ATTEMPTS || !err.is_retryable() {
                    return Err(err);
                }
                let delay = CONNECT_RETRY_DELAYS_MS
                    .get(attempt - 1)
                    .copied()
                    .unwrap_or(750);
                tracing::debug!(
                    attempt,
                    delay_ms = delay,
                    error = %err,
                    "edge handshake failed before any frame was sent; retrying"
                );
                tokio::time::sleep(Duration::from_millis(delay)).await;
                attempt += 1;
            }
        }
    }
}

async fn open(request: Request<()>, ctx: &ProviderContext) -> Result<Ws, OpenError> {
    let connector = tls_connector().map_err(OpenError::Other)?;
    let proxy = ctx
        .proxy_url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty());

    let connected = match proxy {
        None => connect_async_tls_with_config(request, None, true, Some(connector)).await,
        Some(proxy_url) => {
            let tunnel = connect_via_proxy(proxy_url)
                .await
                .map_err(OpenError::Other)?;
            client_async_tls_with_config(request, tunnel, None, Some(connector)).await
        }
    };

    let (stream, response) = connected.map_err(|err| match err {
        WsError::Http(response) => OpenError::Rejected {
            status: response.status().as_u16(),
            date: header_string(response.headers(), DATE),
            body: response
                .body()
                .as_deref()
                .map(|body| String::from_utf8_lossy(body).to_string())
                .unwrap_or_default(),
        },
        other => OpenError::Other(ws_error(other)),
    })?;

    if response.status() != StatusCode::SWITCHING_PROTOCOLS {
        return Err(OpenError::Rejected {
            status: response.status().as_u16(),
            date: header_string(response.headers(), DATE),
            body: String::new(),
        });
    }

    Ok(stream)
}

fn build_request(url: &str) -> Result<Request<()>, ProviderError> {
    let mut request = url
        .into_client_request()
        .map_err(|err| ProviderError::Network(format!("invalid Edge URL: {err}")))?;

    let headers = request.headers_mut();
    headers.insert(USER_AGENT, HeaderValue::from_static(protocol::USER_AGENT));
    headers.insert(ORIGIN, HeaderValue::from_static(protocol::ORIGIN));
    headers.insert(PRAGMA, HeaderValue::from_static("no-cache"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static(protocol::ACCEPT_LANGUAGE),
    );
    headers.insert(
        ACCEPT_ENCODING,
        HeaderValue::from_static("gzip, deflate, br, zstd"),
    );
    headers.insert(
        COOKIE,
        HeaderValue::from_str(&format!("muid={};", protocol::muid()))
            .map_err(|err| ProviderError::Network(format!("invalid muid cookie: {err}")))?,
    );

    Ok(request)
}

/// rustls with the OS trust store — the same TLS story as the HTTP client.
// `ring` is deprecated in rustls 0.23 only because it lacks post-quantum key exchange; we
// keep it deliberately (no C toolchain, no `aws-lc-rs` build) — see docs/02-architecture.md.
#[allow(deprecated)]
fn tls_connector() -> Result<Connector, ProviderError> {
    http::install_crypto_provider();

    static CONFIG: OnceLock<Option<Arc<rustls::ClientConfig>>> = OnceLock::new();
    let config = CONFIG.get_or_init(|| {
        let mut roots = rustls::RootCertStore::empty();
        let loaded = rustls_native_certs::load_native_certs();
        if !loaded.errors.is_empty() {
            tracing::debug!(
                errors = loaded.errors.len(),
                "some native root certificates could not be loaded"
            );
        }
        let (added, ignored) = roots.add_parsable_certificates(loaded.certs);
        tracing::debug!(added, ignored, "edge websocket trust store");
        if added == 0 {
            return None;
        }
        let builder = match rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        {
            Ok(builder) => builder,
            Err(err) => {
                tracing::error!(%err, "rustls rejected the safe default protocol versions");
                return None;
            }
        };

        Some(Arc::new(
            builder.with_root_certificates(roots).with_no_client_auth(),
        ))
    });

    config.clone().map(Connector::Rustls).ok_or_else(|| {
        ProviderError::Network("no trusted root certificates on this machine".into())
    })
}

/// HTTP `CONNECT` tunnel to the Edge host.
///
/// SOCKS is deliberately unsupported: `reqwest` handles SOCKS for the HTTP providers, but
/// this connector only speaks HTTP `CONNECT`, and the alternative is a full SOCKS5 client.
async fn connect_via_proxy(proxy_url: &str) -> Result<TcpStream, ProviderError> {
    let proxy = url::Url::parse(proxy_url)
        .map_err(|err| ProviderError::Unsupported(format!("proxy URL is invalid: {err}")))?;
    if proxy.scheme() != "http" {
        return Err(ProviderError::Unsupported(format!(
            "Edge needs an HTTP proxy for its WebSocket (got {}). Use an HTTP proxy or turn the proxy off.",
            proxy.scheme()
        )));
    }

    let host = proxy
        .host_str()
        .ok_or_else(|| ProviderError::Unsupported("proxy URL has no host".into()))?;
    let port = proxy.port().unwrap_or(8080);

    let mut stream = tokio::time::timeout(http::CONNECT_TIMEOUT, TcpStream::connect((host, port)))
        .await
        .map_err(|_| ProviderError::Timeout)?
        .map_err(|err| ProviderError::Network(format!("proxy connect failed: {err}")))?;

    let target = format!("{host_target}:443", host_target = protocol::HOST);
    let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if !proxy.username().is_empty() || proxy.password().is_some() {
        let credentials = format!(
            "{}:{}",
            proxy.username(),
            proxy.password().unwrap_or_default()
        );
        request.push_str(&format!(
            "Proxy-Authorization: Basic {}\r\n",
            base64::engine::general_purpose::STANDARD.encode(credentials)
        ));
    }
    request.push_str("\r\n");

    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|err| ProviderError::Network(format!("proxy write failed: {err}")))?;

    // Byte-by-byte on purpose: reading ahead would swallow the TLS handshake bytes.
    let mut head = Vec::with_capacity(128);
    let mut byte = [0u8; 1];
    loop {
        let read = tokio::time::timeout(http::CONNECT_TIMEOUT, stream.read(&mut byte))
            .await
            .map_err(|_| ProviderError::Timeout)?
            .map_err(|err| ProviderError::Network(format!("proxy read failed: {err}")))?;
        if read == 0 {
            return Err(ProviderError::Network(
                "proxy closed the CONNECT tunnel".into(),
            ));
        }
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
        if head.len() > 8 * 1024 {
            return Err(ProviderError::Network(
                "proxy CONNECT response is too large".into(),
            ));
        }
    }

    let status_line = String::from_utf8_lossy(&head)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    if !status_line.contains(" 200") {
        return Err(ProviderError::Network(format!(
            "proxy refused CONNECT: {status_line}"
        )));
    }

    Ok(stream)
}

// ── Errors ────────────────────────────────────────────────────────────────────

/// A rejected upgrade. Keyless providers must never surface `Auth` ("your key was
/// rejected") — there is no key — so a rejection is a retryable connection failure.
fn rejected_error(status: u16, body: &str) -> ProviderError {
    let detail = http::truncate_detail(body);
    match status {
        429 => ProviderError::RateLimited {
            retry_after_ms: None,
        },
        _ => ProviderError::Network(format!(
            "Edge rejected the handshake (HTTP {status}): {detail}"
        )),
    }
}

/// Same rule as [`rejected_error`] for the plain-HTTP voice list.
async fn keyless_http_error(response: reqwest::Response) -> ProviderError {
    let status = response.status().as_u16();
    let retry_after = http::retry_after_ms(&response);
    let body = http::read_error_body(response).await;
    match status {
        429 => ProviderError::RateLimited {
            retry_after_ms: retry_after,
        },
        _ => ProviderError::Network(format!(
            "Edge rejected the voice-list request (HTTP {status}): {body}"
        )),
    }
}

fn ws_error(err: WsError) -> ProviderError {
    match err {
        WsError::Http(response) => rejected_error(
            response.status().as_u16(),
            &response
                .body()
                .as_deref()
                .map(|body| String::from_utf8_lossy(body).to_string())
                .unwrap_or_default(),
        ),
        WsError::Io(err) => ProviderError::Network(format!("Edge websocket: {err}")),
        other => ProviderError::Network(format!("Edge websocket: {other}")),
    }
}

fn header_string(
    headers: &tokio_tungstenite::tungstenite::http::HeaderMap,
    name: tokio_tungstenite::tungstenite::http::header::HeaderName,
) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_matches_the_documented_capabilities() {
        let descriptor = EdgeProvider::new().descriptor();
        assert_eq!(descriptor.id, "edge");
        assert_eq!(descriptor.tier, Tier::Keyless);
        assert!(!descriptor.needs_key);
        assert!(descriptor.caps.streaming);
        assert!(descriptor.caps.speed);
        assert!(descriptor.caps.pitch);
        assert!(descriptor.caps.word_timings);
        assert!(!descriptor.caps.style_prompt);
        assert_eq!(descriptor.caps.max_chars, 3000);
    }

    #[test]
    fn a_rejected_handshake_is_never_an_auth_error() {
        let err = rejected_error(403, "Invalid Request");
        assert!(matches!(err, ProviderError::Network(_)));
        assert!(
            err.is_retryable(),
            "the engine may retry with a fresh token"
        );
        assert!(!matches!(err, ProviderError::Auth));

        let limited = rejected_error(429, "");
        assert!(matches!(limited, ProviderError::RateLimited { .. }));
    }

    #[tokio::test]
    async fn a_socks_proxy_is_reported_as_unsupported() {
        let err = connect_via_proxy("socks5://127.0.0.1:7890")
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::Unsupported(_)));
        assert!(!err.is_retryable());

        let err = connect_via_proxy("not a url").await.unwrap_err();
        assert!(matches!(err, ProviderError::Unsupported(_)));
    }

    #[test]
    fn requests_carry_the_browser_headers_and_muid_cookie() {
        let url = protocol::connection_url(1_767_038_400, "abc");
        let request = build_request(&url).unwrap();
        let headers = request.headers();

        assert_eq!(
            headers.get(USER_AGENT).unwrap().to_str().unwrap(),
            protocol::USER_AGENT
        );
        assert_eq!(headers.get(ORIGIN).unwrap(), protocol::ORIGIN);
        assert_eq!(headers.get(PRAGMA).unwrap(), "no-cache");
        assert_eq!(headers.get(CACHE_CONTROL).unwrap(), "no-cache");
        assert_eq!(
            headers.get(ACCEPT_LANGUAGE).unwrap(),
            protocol::ACCEPT_LANGUAGE
        );
        assert!(
            headers
                .get(COOKIE)
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("muid=")
        );
        assert!(request.uri().to_string().contains("Sec-MS-GEC="));
    }
}
