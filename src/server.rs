//! Server side — public HTTP edge + WS rendezvous registry.

use std::collections::HashMap;
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::body::{Body, Bytes};
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{DefaultBodyLimit, Path, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router, routing::any};
use clap::Args;
use futures::{SinkExt, Stream, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, mpsc};
use tokio_stream::wrappers::UnboundedReceiverStream;
use tower_http::trace::TraceLayer;

use crate::admin::StatsSnapshot;
use crate::auth::{AuthConfig, AuthOutcome};
use crate::config::ServerSettings;
use crate::protocol::{ControlFrame, KIND_RES_BODY, PROTOCOL_VERSION, decode_body, encode_body};
use crate::rate_limit::TokenBucket;
use crate::registry::{OpenStreamError, Registry, TunnelSender};
use crate::stream::{OutboundFrame, ResponseHeadData};

#[derive(Args, Debug, Clone)]
pub struct ServerArgs {
    /// HTTP/WS listen address.
    #[arg(long, env = "RSCLAW_TUNNEL_LISTEN", default_value = "0.0.0.0:7777")]
    pub listen: String,
    /// Comma-separated bearer tokens that authorize clients to register
    /// a tunnel_id. Public-side A2A auth is separate (passed through
    /// after edge filtering).
    #[arg(long, env = "RSCLAW_TUNNEL_REGISTER_TOKENS")]
    pub register_tokens: Option<String>,
    /// JSON file containing per-tunnel public A2A bearer/API-key allow-lists.
    #[arg(long, env = "RSCLAW_TUNNEL_A2A_AUTH_FILE")]
    pub a2a_auth_file: Option<String>,
    /// Explicitly allow clients to register without a register token.
    #[arg(
        long,
        env = "RSCLAW_TUNNEL_ALLOW_OPEN_REGISTRATION",
        default_value_t = false
    )]
    pub allow_open_registration: bool,
    /// Maximum concurrent public streams per tunnel.
    #[arg(
        long,
        env = "RSCLAW_TUNNEL_MAX_STREAMS_PER_TUNNEL",
        default_value_t = 256
    )]
    pub max_streams_per_tunnel: usize,
    /// Maximum public request body bytes accepted before forwarding.
    #[arg(long, env = "RSCLAW_TUNNEL_MAX_REQUEST_BODY_BYTES", default_value_t = 25 * 1024 * 1024)]
    pub max_request_body_bytes: usize,
    /// Per-tunnel request budget. 0 disables this limiter.
    #[arg(
        long,
        env = "RSCLAW_TUNNEL_REQUESTS_PER_MINUTE_PER_TUNNEL",
        default_value_t = 600
    )]
    pub requests_per_minute_per_tunnel: u32,
    /// Per-RPC-method request budget. 0 disables this limiter.
    #[arg(
        long,
        env = "RSCLAW_TUNNEL_REQUESTS_PER_MINUTE_PER_METHOD",
        default_value_t = 120
    )]
    pub requests_per_minute_per_method: u32,
    /// Grace period for shutdown drain.
    #[arg(
        long,
        env = "RSCLAW_TUNNEL_SHUTDOWN_GRACE_SECONDS",
        default_value_t = 15
    )]
    pub shutdown_grace_seconds: u64,
}

pub async fn run(args: ServerArgs) -> Result<()> {
    let settings = ServerSettings::from_args(args)?;
    let listener = TcpListener::bind(settings.listen)
        .await
        .with_context(|| format!("bind {}", settings.listen))?;
    let app = app(settings).await?;

    tracing::info!(listen = %listener.local_addr()?, "rsclaw-tunnel server listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("serve rsclaw-tunnel server")
}

#[derive(Clone)]
pub struct AppState {
    settings: ServerSettings,
    registry: Registry,
    auth: AuthConfig,
    limiters: Arc<Mutex<Limiters>>,
}

#[derive(Debug, Default)]
struct Limiters {
    per_tunnel: HashMap<String, TokenBucket>,
    per_method: HashMap<String, TokenBucket>,
}

pub async fn app(settings: ServerSettings) -> Result<Router> {
    let auth = match &settings.a2a_auth_file {
        Some(path) => {
            let json = tokio::fs::read_to_string(path)
                .await
                .with_context(|| format!("read A2A auth file {}", path.display()))?;
            AuthConfig::from_json(&json)?
        }
        None => AuthConfig::default(),
    };

    let state = AppState {
        registry: Registry::new(settings.max_streams_per_tunnel),
        settings,
        auth,
        limiters: Arc::new(Mutex::new(Limiters::default())),
    };

    let max_request_body_bytes = state.settings.max_request_body_bytes;

    Ok(Router::new()
        .route("/_admin/stats", get(admin_stats))
        .route("/_tunnel", get(tunnel_ws))
        .route("/{tunnel_id}", any(proxy_root))
        .route("/{tunnel_id}/{*path}", any(proxy))
        .layer(DefaultBodyLimit::max(max_request_body_bytes))
        .layer(TraceLayer::new_for_http())
        .with_state(state))
}

async fn admin_stats(State(state): State<AppState>) -> Json<StatsSnapshot> {
    Json(state.registry.stats_snapshot().await)
}

async fn tunnel_ws(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| handle_tunnel_socket(socket, state))
}

async fn handle_tunnel_socket(mut socket: WebSocket, state: AppState) {
    let Some(Ok(Message::Text(text))) = socket.recv().await else {
        tracing::warn!("tunnel websocket closed before hello");
        return;
    };

    let Ok(ControlFrame::Hello {
        protocol_version,
        tunnel_id,
        bearer,
    }) = serde_json::from_str::<ControlFrame>(&text)
    else {
        let _ = socket
            .send(Message::Text(
                serde_json::to_string(&ControlFrame::ResponseEnd {
                    stream_id: 0,
                    error: Some("expected hello".to_string()),
                })
                .expect("serialize error")
                .into(),
            ))
            .await;
        return;
    };

    if protocol_version != PROTOCOL_VERSION {
        tracing::warn!(tunnel_id, protocol_version, "protocol version mismatch");
        return;
    }

    if !registration_allowed(&state.settings, bearer.as_deref()) {
        tracing::warn!(tunnel_id, "tunnel registration rejected");
        return;
    }

    let (mut ws_tx, mut ws_rx) = socket.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<OutboundFrame>();
    if let Err(error) = state
        .registry
        .register(tunnel_id.clone(), TunnelSender::new(out_tx))
        .await
    {
        tracing::warn!(tunnel_id, %error, "duplicate tunnel registration rejected");
        let _ = ws_tx.send(Message::Close(None)).await;
        return;
    }

    let ack = ControlFrame::HelloAck {
        protocol_version: PROTOCOL_VERSION,
        server_id: state.registry.stats_snapshot().await.server_id,
    };
    if ws_tx
        .send(Message::Text(
            serde_json::to_string(&ack)
                .expect("serialize hello ack")
                .into(),
        ))
        .await
        .is_err()
    {
        state.registry.unregister(&tunnel_id).await;
        return;
    }

    let writer = tokio::spawn(async move {
        while let Some(frame) = out_rx.recv().await {
            let message = match frame {
                OutboundFrame::Control(control) => Message::Text(
                    serde_json::to_string(&control)
                        .expect("serialize frame")
                        .into(),
                ),
                OutboundFrame::Binary(bytes) => Message::Binary(bytes.into()),
            };
            if ws_tx.send(message).await.is_err() {
                break;
            }
        }
    });

    while let Some(message) = ws_rx.next().await {
        match message {
            Ok(Message::Text(text)) => handle_client_control(&state, &tunnel_id, &text).await,
            Ok(Message::Binary(buf)) => handle_client_body(&state, &tunnel_id, &buf).await,
            Ok(Message::Close(_)) => break,
            Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => {}
            Err(err) => {
                tracing::warn!(tunnel_id, %err, "tunnel websocket read failed");
                break;
            }
        }
    }

    writer.abort();
    state.registry.unregister(&tunnel_id).await;
}

async fn handle_client_control(state: &AppState, tunnel_id: &str, text: &str) {
    match serde_json::from_str::<ControlFrame>(text) {
        Ok(ControlFrame::ResponseHead {
            stream_id,
            status,
            headers,
        }) => {
            let _ = state
                .registry
                .send_response_head(tunnel_id, stream_id, ResponseHeadData { status, headers })
                .await;
        }
        Ok(ControlFrame::ResponseEnd { stream_id, error }) => {
            if let Some(error) = error {
                tracing::warn!(
                    tunnel_id,
                    stream_id,
                    error,
                    "client stream ended with error"
                );
            }
            state.registry.finish_stream(tunnel_id, stream_id).await;
        }
        Ok(ControlFrame::Cancel { stream_id }) => {
            state.registry.finish_stream(tunnel_id, stream_id).await;
        }
        Ok(frame) => {
            tracing::debug!(tunnel_id, ?frame, "ignored unexpected client control frame");
        }
        Err(err) => tracing::warn!(tunnel_id, %err, "invalid client control frame"),
    }
}

async fn handle_client_body(state: &AppState, tunnel_id: &str, buf: &[u8]) {
    let Some((stream_id, kind, payload)) = decode_body(buf) else {
        tracing::warn!(tunnel_id, "invalid client body frame");
        return;
    };
    if kind != KIND_RES_BODY {
        tracing::warn!(tunnel_id, stream_id, kind, "unexpected client body kind");
        return;
    }
    state
        .registry
        .send_response_body(tunnel_id, stream_id, Bytes::copy_from_slice(payload))
        .await;
}

async fn proxy_root(
    State(state): State<AppState>,
    Path(tunnel_id): Path<String>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    proxy_inner(state, tunnel_id, String::new(), method, uri, headers, body).await
}

async fn proxy(
    State(state): State<AppState>,
    Path((tunnel_id, path)): Path<(String, String)>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    proxy_inner(state, tunnel_id, path, method, uri, headers, body).await
}

async fn proxy_inner(
    state: AppState,
    tunnel_id: String,
    path: String,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Encrypted gateway traffic carries its credential inside the
    // ciphertext, so the edge cannot check it; the gateway authenticates it.
    let outcome = if is_e2e_path(&path) {
        AuthOutcome::OpenTunnel
    } else {
        state.auth.check(
            &tunnel_id,
            bearer_token(&headers).as_deref(),
            api_key(&headers).as_deref(),
        )
    };
    match outcome {
        AuthOutcome::Allow | AuthOutcome::OpenTunnel => {}
        AuthOutcome::MissingToken => {
            state.registry.count_auth_reject().await;
            return (StatusCode::UNAUTHORIZED, "missing token").into_response();
        }
        AuthOutcome::InvalidToken => {
            state.registry.count_auth_reject().await;
            return (StatusCode::FORBIDDEN, "invalid token").into_response();
        }
    }

    if body.len() > state.settings.max_request_body_bytes {
        return (StatusCode::PAYLOAD_TOO_LARGE, "request body too large").into_response();
    }

    let rpc_method = parse_rpc_method(&body);
    if !check_rate_limit(&state, &tunnel_id, rpc_method.as_deref()).await {
        state.registry.count_rate_limit_reject().await;
        return Response::builder()
            .status(StatusCode::TOO_MANY_REQUESTS)
            .header(axum::http::header::RETRY_AFTER, "1")
            .body(Body::from("rate limited"))
            .expect("build rate-limit response");
    }

    let mut stream = match state.registry.open_stream(&tunnel_id).await {
        Ok(stream) => stream,
        Err(OpenStreamError::NotConnected) => {
            return (StatusCode::BAD_GATEWAY, "tunnel is not connected").into_response();
        }
        Err(OpenStreamError::CapacityReached) => {
            return (StatusCode::SERVICE_UNAVAILABLE, "tunnel is at capacity").into_response();
        }
    };

    let request_path = public_path(path, &uri);
    let request_head = ControlFrame::RequestHead {
        stream_id: stream.stream_id,
        method: method.to_string(),
        path: request_path,
        headers: filtered_headers(&headers),
        rpc_method,
    };

    let send_result = stream
        .tunnel_tx
        .send(OutboundFrame::Control(request_head))
        .and_then(|_| {
            stream.tunnel_tx.send(OutboundFrame::Binary(encode_body(
                stream.stream_id,
                crate::protocol::KIND_REQ_BODY,
                &body,
            )))
        })
        .and_then(|_| {
            stream
                .tunnel_tx
                .send(OutboundFrame::Control(ControlFrame::RequestEnd {
                    stream_id: stream.stream_id,
                }))
        });

    if send_result.is_err() {
        state
            .registry
            .finish_stream(&tunnel_id, stream.stream_id)
            .await;
        return (StatusCode::BAD_GATEWAY, "tunnel write failed").into_response();
    }

    let Some(head) = tokio::time::timeout(Duration::from_secs(30), stream.response.recv_head())
        .await
        .ok()
        .flatten()
    else {
        state
            .registry
            .finish_stream(&tunnel_id, stream.stream_id)
            .await;
        return (StatusCode::BAD_GATEWAY, "tunnel response timeout").into_response();
    };

    let body_stream = CancelOnDropStream {
        inner: UnboundedReceiverStream::new(stream.response.into_body_receiver()),
        tunnel_tx: stream.tunnel_tx.clone(),
        registry: state.registry.clone(),
        tunnel_id: tunnel_id.clone(),
        stream_id: stream.stream_id,
    }
    .map(Ok::<Bytes, Infallible>);
    let mut builder = Response::builder().status(head.status);
    for (name, value) in head.headers {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(&value),
        ) {
            builder = builder.header(name, value);
        }
    }
    builder
        .body(Body::from_stream(body_stream))
        .unwrap_or_else(|_| (StatusCode::BAD_GATEWAY, "invalid response").into_response())
}

struct CancelOnDropStream {
    inner: UnboundedReceiverStream<Bytes>,
    tunnel_tx: TunnelSender,
    registry: Registry,
    tunnel_id: String,
    stream_id: u32,
}

impl Stream for CancelOnDropStream {
    type Item = Bytes;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.inner).poll_next(cx)
    }
}

impl Drop for CancelOnDropStream {
    fn drop(&mut self) {
        let _ = self
            .tunnel_tx
            .send(OutboundFrame::Control(ControlFrame::Cancel {
                stream_id: self.stream_id,
            }));
        let registry = self.registry.clone();
        let tunnel_id = self.tunnel_id.clone();
        let stream_id = self.stream_id;
        tokio::spawn(async move {
            registry.finish_stream(&tunnel_id, stream_id).await;
        });
    }
}

fn registration_allowed(settings: &ServerSettings, bearer: Option<&str>) -> bool {
    if settings.register_tokens.is_empty() {
        return settings.allow_open_registration;
    }
    let Some(bearer) = bearer else {
        return false;
    };
    settings.register_tokens.iter().any(|token| token == bearer)
}

async fn check_rate_limit(state: &AppState, tunnel_id: &str, rpc_method: Option<&str>) -> bool {
    let mut limiters = state.limiters.lock().await;
    if state.settings.requests_per_minute_per_tunnel > 0 {
        let bucket = limiters
            .per_tunnel
            .entry(tunnel_id.to_string())
            .or_insert_with(|| {
                TokenBucket::new(
                    state.settings.requests_per_minute_per_tunnel,
                    state.settings.requests_per_minute_per_tunnel,
                )
            });
        if !bucket.try_take() {
            return false;
        }
    }

    if let Some(rpc_method) = rpc_method
        && state.settings.requests_per_minute_per_method > 0
    {
        let key = format!("{tunnel_id}:{rpc_method}");
        let bucket = limiters.per_method.entry(key).or_insert_with(|| {
            TokenBucket::new(
                state.settings.requests_per_minute_per_method,
                state.settings.requests_per_minute_per_method,
            )
        });
        if !bucket.try_take() {
            return false;
        }
    }

    true
}

/// The gateway's end-to-end encrypted endpoints. Matched exactly, so no
/// other path can borrow the exemption from the edge token check.
const E2E_PATHS: &[&str] = &[
    "api/v1/e2e/handshake",
    "api/v1/e2e/call",
    "api/v1/e2e/events",
];

fn is_e2e_path(path: &str) -> bool {
    E2E_PATHS.contains(&path)
}

fn public_path(path: String, uri: &Uri) -> String {
    let mut public_path = if path.is_empty() {
        "/".to_string()
    } else {
        format!("/{path}")
    };
    if let Some(query) = uri.query() {
        public_path.push('?');
        public_path.push_str(query);
    }
    public_path
}

fn filtered_headers(headers: &HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            let name = name.as_str().to_ascii_lowercase();
            if matches!(
                name.as_str(),
                "host" | "connection" | "content-length" | "transfer-encoding"
            ) {
                return None;
            }
            Some((name, value.to_str().ok()?.to_string()))
        })
        .collect()
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    value
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(ToOwned::to_owned)
}

fn api_key(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-api-key")?
        .to_str()
        .ok()
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(ToOwned::to_owned)
}

fn parse_rpc_method(body: &[u8]) -> Option<String> {
    let json: serde_json::Value = serde_json::from_slice(body).ok()?;
    json.get("method")?.as_str().map(ToOwned::to_owned)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        else {
            return;
        };
        signal.recv().await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
