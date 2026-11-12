use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use futures::{SinkExt, Stream};
use rsclaw_tunnel::client::{ClientArgs, run_once};
use rsclaw_tunnel::config::ServerSettings;
use rsclaw_tunnel::protocol::ControlFrame;
use rsclaw_tunnel::server::{ServerArgs, app};
use serde_json::json;
use tokio::net::TcpListener;
use tokio_stream::StreamExt as TokioStreamExt;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

#[tokio::test]
async fn unknown_tunnel_returns_bad_gateway() {
    let tunnel = spawn_tunnel_server(Some("reg-token")).await;
    let response = reqwest::get(format!(
        "{}/missing/.well-known/agent.json",
        tunnel.http_url
    ))
    .await
    .expect("request unknown tunnel");

    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);

    tunnel.abort();
}

#[tokio::test]
async fn unauthorized_registration_is_rejected() {
    let tunnel = spawn_tunnel_server(Some("reg-token")).await;
    let mock = spawn_mock_rsclaw().await;

    let result = run_once(ClientArgs {
        server: tunnel.ws_url.clone(),
        tunnel_id: "alice".to_string(),
        token: Some("wrong-token".to_string()),
        local_port: mock.addr.port(),
    })
    .await;

    assert!(result.is_err());

    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn protocol_version_mismatch_is_rejected() {
    let tunnel = spawn_tunnel_server(Some("reg-token")).await;
    let (mut ws, _) = connect_async(format!("{}/_tunnel", tunnel.ws_url))
        .await
        .expect("connect websocket");
    let hello = ControlFrame::Hello {
        protocol_version: 999,
        tunnel_id: "alice".to_string(),
        bearer: Some("reg-token".to_string()),
    };

    ws.send(Message::Text(
        serde_json::to_string(&hello).expect("hello json").into(),
    ))
    .await
    .expect("send mismatched hello");

    let next = tokio::time::timeout(Duration::from_secs(1), futures::StreamExt::next(&mut ws))
        .await
        .expect("websocket closes promptly");
    assert!(matches!(
        next,
        Some(Ok(Message::Close(_))) | Some(Err(_)) | None
    ));

    tunnel.abort();
}

#[tokio::test]
async fn forwarded_requests_are_marked_for_the_gateway() {
    let tunnel = spawn_tunnel_server(Some("reg-token")).await;
    let mock = spawn_mock_rsclaw().await;
    let client = spawn_client(&tunnel, &mock).await;

    wait_for_tunnel(&tunnel, "alice").await;

    let url = format!("{}/alice/headers", tunnel.http_url);
    let http = reqwest::Client::new();
    let bare: serde_json::Value = http.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(bare["forwarded"], "for=_rsclaw-tunnel");

    // A proxy in front already marked it: kept as is, no second mark.
    let proxied: serde_json::Value = http
        .get(&url)
        .header("x-forwarded-for", "203.0.113.7")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(proxied["x-forwarded-for"], "203.0.113.7");
    assert!(proxied["forwarded"].is_null());

    client.abort();
    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn get_request_forwards_to_local_gateway() {
    let tunnel = spawn_tunnel_server(Some("reg-token")).await;
    let mock = spawn_mock_rsclaw().await;
    let client = spawn_client(&tunnel, &mock).await;

    wait_for_tunnel(&tunnel, "alice").await;

    let json: serde_json::Value =
        reqwest::get(format!("{}/alice/.well-known/agent.json", tunnel.http_url))
            .await
            .expect("get agent card")
            .json()
            .await
            .expect("agent card json");

    assert_eq!(json["name"], "mock-agent");

    client.abort();
    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn post_json_rpc_forwards_to_local_gateway() {
    let tunnel = spawn_tunnel_server(Some("reg-token")).await;
    let mock = spawn_mock_rsclaw().await;
    let client = spawn_client(&tunnel, &mock).await;

    wait_for_tunnel(&tunnel, "alice").await;

    let response: serde_json::Value = reqwest::Client::new()
        .post(format!("{}/alice/api/v1/a2a", tunnel.http_url))
        .json(&json!({"jsonrpc":"2.0","id":"1","method":"message/send"}))
        .send()
        .await
        .expect("post json-rpc")
        .json()
        .await
        .expect("json-rpc response");

    assert_eq!(response["result"]["echo_method"], "message/send");

    client.abort();
    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn sse_response_streams_through_tunnel() {
    let tunnel = spawn_tunnel_server(Some("reg-token")).await;
    let mock = spawn_mock_rsclaw().await;
    let client = spawn_client(&tunnel, &mock).await;

    wait_for_tunnel(&tunnel, "alice").await;

    let text = reqwest::get(format!("{}/alice/stream", tunnel.http_url))
        .await
        .expect("get stream")
        .text()
        .await
        .expect("stream text");

    assert!(text.contains("event: message"));
    assert!(text.contains("data: one"));
    assert!(text.contains("data: two"));

    client.abort();
    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn public_disconnect_cancels_the_local_stream() {
    let tunnel = spawn_tunnel_server(Some("reg-token")).await;
    let cancelled = Arc::new(AtomicBool::new(false));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind cancellable mock");
    let addr = listener.local_addr().expect("cancellable mock addr");
    let route_cancelled = cancelled.clone();
    let router = Router::new().route(
        "/slow-stream",
        get(move || {
            let route_cancelled = route_cancelled.clone();
            async move {
                let mut headers = HeaderMap::new();
                headers.insert(
                    axum::http::header::CONTENT_TYPE,
                    HeaderValue::from_static("text/event-stream"),
                );
                (
                    headers,
                    Body::from_stream(PendingBody {
                        dropped: route_cancelled,
                    }),
                )
            }
        }),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, router)
            .await
            .expect("serve cancellable mock");
    });
    let mock = MockHandle { addr, task };
    let client = spawn_client(&tunnel, &mock).await;
    wait_for_tunnel(&tunnel, "alice").await;

    let response = reqwest::get(format!("{}/alice/slow-stream", tunnel.http_url))
        .await
        .expect("open public stream");
    assert_eq!(response.status(), StatusCode::OK);
    drop(response);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !cancelled.load(Ordering::SeqCst) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        cancelled.load(Ordering::SeqCst),
        "local response stream was not cancelled"
    );

    client.abort();
    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn saturated_tunnel_returns_service_unavailable() {
    let tunnel = spawn_tunnel_server_with(ServerOptions {
        register_token: Some("reg-token"),
        max_streams_per_tunnel: 1,
        ..ServerOptions::default()
    })
    .await;
    let dropped = Arc::new(AtomicBool::new(false));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind saturation mock");
    let addr = listener.local_addr().expect("saturation mock addr");
    let route_dropped = dropped.clone();
    let router = Router::new().route(
        "/slow-stream",
        get(move || {
            let route_dropped = route_dropped.clone();
            async move {
                let mut headers = HeaderMap::new();
                headers.insert(
                    axum::http::header::CONTENT_TYPE,
                    HeaderValue::from_static("text/event-stream"),
                );
                (
                    headers,
                    Body::from_stream(PendingBody {
                        dropped: route_dropped,
                    }),
                )
            }
        }),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, router)
            .await
            .expect("serve saturation mock");
    });
    let mock = MockHandle { addr, task };
    let client = spawn_client(&tunnel, &mock).await;
    wait_for_tunnel(&tunnel, "alice").await;

    let first = reqwest::get(format!("{}/alice/slow-stream", tunnel.http_url))
        .await
        .expect("open first stream");
    assert_eq!(first.status(), StatusCode::OK);
    let second = reqwest::get(format!("{}/alice/slow-stream", tunnel.http_url))
        .await
        .expect("open saturated stream");
    assert_eq!(second.status(), StatusCode::SERVICE_UNAVAILABLE);
    drop(first);

    client.abort();
    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn edge_a2a_auth_rejects_before_forwarding() {
    let auth_file = write_auth_file().await;
    let tunnel = spawn_tunnel_server_with(ServerOptions {
        register_token: Some("reg-token"),
        a2a_auth_file: Some(auth_file),
        ..ServerOptions::default()
    })
    .await;
    let mock = spawn_mock_rsclaw().await;
    let client = spawn_client(&tunnel, &mock).await;

    wait_for_tunnel(&tunnel, "alice").await;

    let missing = reqwest::get(format!("{}/alice/.well-known/agent.json", tunnel.http_url))
        .await
        .expect("missing auth request");
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);

    let invalid = reqwest::Client::new()
        .get(format!("{}/alice/.well-known/agent.json", tunnel.http_url))
        .bearer_auth("wrong")
        .send()
        .await
        .expect("invalid auth request");
    assert_eq!(invalid.status(), StatusCode::FORBIDDEN);

    let valid = reqwest::Client::new()
        .get(format!("{}/alice/.well-known/agent.json", tunnel.http_url))
        .bearer_auth("agent-token")
        .send()
        .await
        .expect("valid auth request");
    assert_eq!(valid.status(), StatusCode::OK);

    client.abort();
    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn edge_auth_leaves_encrypted_calls_to_the_gateway() {
    let auth_file = write_auth_file().await;
    let tunnel = spawn_tunnel_server_with(ServerOptions {
        register_token: Some("reg-token"),
        a2a_auth_file: Some(auth_file),
        ..ServerOptions::default()
    })
    .await;
    let mock = spawn_mock_rsclaw().await;
    let client = spawn_client(&tunnel, &mock).await;

    wait_for_tunnel(&tunnel, "alice").await;

    let http = reqwest::Client::new();
    let call = http
        .post(format!("{}/alice/api/v1/e2e/call", tunnel.http_url))
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"sealed"}))
        .send()
        .await
        .expect("encrypted call");
    assert_eq!(call.status(), StatusCode::OK);

    for path in ["api/v1/e2e/../a2a", "api/v1/e2e/callx", "api/v1/a2a"] {
        let other = http
            .post(format!("{}/alice/{path}", tunnel.http_url))
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"x"}))
            .send()
            .await
            .expect("plain call");
        assert_eq!(other.status(), StatusCode::UNAUTHORIZED, "{path}");
    }

    let unknown = http
        .post(format!("{}/bob/api/v1/e2e/call", tunnel.http_url))
        .send()
        .await
        .expect("unknown tunnel");
    assert_eq!(unknown.status(), StatusCode::BAD_GATEWAY);

    client.abort();
    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn per_tunnel_rate_limit_returns_429() {
    let tunnel = spawn_tunnel_server_with(ServerOptions {
        register_token: Some("reg-token"),
        requests_per_minute_per_tunnel: 1,
        ..ServerOptions::default()
    })
    .await;
    let mock = spawn_mock_rsclaw().await;
    let client = spawn_client(&tunnel, &mock).await;

    wait_for_tunnel(&tunnel, "alice").await;

    let first = reqwest::get(format!("{}/alice/.well-known/agent.json", tunnel.http_url))
        .await
        .expect("first request");
    assert_eq!(first.status(), StatusCode::OK);

    let second = reqwest::get(format!("{}/alice/.well-known/agent.json", tunnel.http_url))
        .await
        .expect("second request");
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);

    client.abort();
    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn per_method_rate_limit_returns_429() {
    let tunnel = spawn_tunnel_server_with(ServerOptions {
        register_token: Some("reg-token"),
        requests_per_minute_per_method: 1,
        ..ServerOptions::default()
    })
    .await;
    let mock = spawn_mock_rsclaw().await;
    let client = spawn_client(&tunnel, &mock).await;
    let http = reqwest::Client::new();

    wait_for_tunnel(&tunnel, "alice").await;

    let first = http
        .post(format!("{}/alice/api/v1/a2a", tunnel.http_url))
        .json(&json!({"jsonrpc":"2.0","id":"1","method":"message/send"}))
        .send()
        .await
        .expect("first rpc");
    assert_eq!(first.status(), StatusCode::OK);

    let second = http
        .post(format!("{}/alice/api/v1/a2a", tunnel.http_url))
        .json(&json!({"jsonrpc":"2.0","id":"2","method":"message/send"}))
        .send()
        .await
        .expect("second rpc");
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);

    client.abort();
    tunnel.abort();
    mock.abort();
}

#[tokio::test]
async fn request_body_limit_returns_413() {
    let tunnel = spawn_tunnel_server_with(ServerOptions {
        register_token: Some("reg-token"),
        max_request_body_bytes: 4,
        ..ServerOptions::default()
    })
    .await;
    let mock = spawn_mock_rsclaw().await;
    let client = spawn_client(&tunnel, &mock).await;

    wait_for_tunnel(&tunnel, "alice").await;

    let response = reqwest::Client::new()
        .post(format!("{}/alice/api/v1/a2a", tunnel.http_url))
        .body("too large")
        .send()
        .await
        .expect("large request");
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);

    client.abort();
    tunnel.abort();
    mock.abort();
}

struct ServerHandle {
    http_url: String,
    ws_url: String,
    task: tokio::task::JoinHandle<()>,
}

impl ServerHandle {
    fn abort(self) {
        self.task.abort();
    }
}

struct MockHandle {
    addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl MockHandle {
    fn abort(self) {
        self.task.abort();
    }
}

async fn spawn_tunnel_server(register_token: Option<&str>) -> ServerHandle {
    spawn_tunnel_server_with(ServerOptions {
        register_token,
        ..ServerOptions::default()
    })
    .await
}

#[derive(Default)]
struct ServerOptions<'a> {
    register_token: Option<&'a str>,
    a2a_auth_file: Option<PathBuf>,
    max_streams_per_tunnel: usize,
    max_request_body_bytes: usize,
    requests_per_minute_per_tunnel: u32,
    requests_per_minute_per_method: u32,
}

async fn spawn_tunnel_server_with(options: ServerOptions<'_>) -> ServerHandle {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind tunnel");
    let addr = listener.local_addr().expect("tunnel addr");
    let max_streams_per_tunnel = if options.max_streams_per_tunnel == 0 {
        16
    } else {
        options.max_streams_per_tunnel
    };
    let max_request_body_bytes = if options.max_request_body_bytes == 0 {
        1024 * 1024
    } else {
        options.max_request_body_bytes
    };
    let settings = ServerSettings::from_args(ServerArgs {
        listen: addr.to_string(),
        register_tokens: options.register_token.map(ToOwned::to_owned),
        a2a_auth_file: options
            .a2a_auth_file
            .as_ref()
            .map(|path| path.display().to_string()),
        allow_open_registration: options.register_token.is_none(),
        max_streams_per_tunnel,
        max_request_body_bytes,
        requests_per_minute_per_tunnel: options.requests_per_minute_per_tunnel,
        requests_per_minute_per_method: options.requests_per_minute_per_method,
        shutdown_grace_seconds: 1,
    })
    .expect("settings");
    let router = app(settings).await.expect("app");
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve tunnel");
    });

    ServerHandle {
        http_url: format!("http://{addr}"),
        ws_url: format!("ws://{addr}"),
        task,
    }
}

async fn write_auth_file() -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("rsclaw-tunnel-auth-{}.json", uuid::Uuid::new_v4()));
    tokio::fs::write(
        &path,
        r#"{"tunnels":{"alice":{"bearer_tokens":["agent-token"],"api_keys":["agent-key"]}}}"#,
    )
    .await
    .expect("write auth file");
    path
}

async fn forwarding_headers(headers: HeaderMap) -> Json<serde_json::Value> {
    let get = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    Json(json!({"forwarded": get("forwarded"), "x-forwarded-for": get("x-forwarded-for")}))
}

async fn spawn_mock_rsclaw() -> MockHandle {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
    let addr = listener.local_addr().expect("mock addr");
    let router = Router::new()
        .route("/.well-known/agent.json", get(agent_card))
        .route("/api/v1/a2a", post(json_rpc))
        .route("/api/v1/e2e/call", post(json_rpc))
        .route("/stream", get(sse))
        .route("/headers", get(forwarding_headers));
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve mock");
    });

    MockHandle { addr, task }
}

async fn spawn_client(
    tunnel: &ServerHandle,
    mock: &MockHandle,
) -> tokio::task::JoinHandle<anyhow::Result<()>> {
    tokio::spawn(run_once(ClientArgs {
        server: tunnel.ws_url.clone(),
        tunnel_id: "alice".to_string(),
        token: Some("reg-token".to_string()),
        local_port: mock.addr.port(),
    }))
}

async fn wait_for_tunnel(tunnel: &ServerHandle, tunnel_id: &str) {
    let client = reqwest::Client::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        if let Ok(response) = client
            .get(format!("{}/_admin/stats", tunnel.http_url))
            .send()
            .await
            && let Ok(stats) = response.json::<serde_json::Value>().await
            && stats["connected_tunnels"] == 1
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("tunnel {tunnel_id} did not connect before timeout");
}

async fn agent_card() -> Json<serde_json::Value> {
    Json(json!({"name":"mock-agent"}))
}

async fn json_rpc(Json(body): Json<serde_json::Value>) -> Json<serde_json::Value> {
    Json(json!({
        "jsonrpc": "2.0",
        "id": body["id"].clone(),
        "result": {"echo_method": body["method"].clone()}
    }))
}

struct PendingBody {
    dropped: Arc<AtomicBool>,
}

impl Stream for PendingBody {
    type Item = Result<Bytes, Infallible>;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Pending
    }
}

impl Drop for PendingBody {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
    }
}

async fn sse() -> impl IntoResponse {
    let stream = tokio_stream::iter([
        Ok::<Bytes, std::io::Error>(Bytes::from_static(b"event: message\ndata: one\n\n")),
        Ok::<Bytes, std::io::Error>(Bytes::from_static(b"event: message\ndata: two\n\n")),
    ])
    .throttle(Duration::from_millis(10));
    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    (headers, Body::from_stream(stream))
}
