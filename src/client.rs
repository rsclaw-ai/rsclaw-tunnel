//! Client side — long-lived WS to the server, forwarding into local rsclaw.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Args;
use futures::{SinkExt, StreamExt};
use reqwest::Method;
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

use crate::protocol::{
    ControlFrame, KIND_REQ_BODY, KIND_RES_BODY, PROTOCOL_VERSION, StreamId, decode_body,
    encode_body,
};

#[derive(Args, Debug, Clone)]
pub struct ClientArgs {
    /// WSS URL of the tunnel server.
    #[arg(long, env = "RSCLAW_TUNNEL_SERVER")]
    pub server: String,
    /// Tunnel id (becomes URL path prefix on the server side).
    #[arg(long, env = "RSCLAW_TUNNEL_ID")]
    pub tunnel_id: String,
    /// Bearer token used to authorize this client with the server (NOT
    /// the A2A bearer — that's between the public caller and the agent).
    #[arg(long, env = "RSCLAW_TUNNEL_TOKEN")]
    pub token: Option<String>,
    /// Local rsclaw gateway port. Default matches `rsclaw start`.
    #[arg(long, env = "RSCLAW_TUNNEL_LOCAL_PORT", default_value_t = 18888)]
    pub local_port: u16,
}

pub async fn run(args: ClientArgs) -> Result<()> {
    let mut backoff = Duration::from_secs(1);
    loop {
        match run_once(args.clone()).await {
            Ok(()) => tracing::warn!("tunnel websocket closed"),
            Err(err) => {
                tracing::warn!(error = %format!("{err:#}"), "tunnel client connection failed")
            }
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

pub async fn run_once(args: ClientArgs) -> Result<()> {
    let url = tunnel_url(&args.server);
    let (ws, _) = connect_async(&url)
        .await
        .with_context(|| format!("connect tunnel websocket {url}"))?;
    let (mut ws_tx, mut ws_rx) = ws.split();

    let hello = ControlFrame::Hello {
        protocol_version: PROTOCOL_VERSION,
        tunnel_id: args.tunnel_id.clone(),
        bearer: args.token.clone(),
    };
    ws_tx
        .send(Message::Text(
            serde_json::to_string(&hello)
                .expect("serialize hello")
                .into(),
        ))
        .await
        .context("send hello")?;

    let Some(Ok(Message::Text(text))) = ws_rx.next().await else {
        anyhow::bail!("server closed before hello ack");
    };
    match serde_json::from_str::<ControlFrame>(&text)? {
        ControlFrame::HelloAck {
            protocol_version, ..
        } if protocol_version == PROTOCOL_VERSION => {}
        frame => anyhow::bail!("unexpected hello response: {frame:?}"),
    }

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Message>();
    let writer = tokio::spawn(async move {
        while let Some(message) = out_rx.recv().await {
            if ws_tx.send(message).await.is_err() {
                break;
            }
        }
    });

    let http = reqwest::Client::new();
    let mut pending: HashMap<StreamId, LocalRequest> = HashMap::new();
    let mut active: HashMap<StreamId, tokio::task::AbortHandle> = HashMap::new();
    let (done_tx, mut done_rx) = mpsc::unbounded_channel::<StreamId>();

    loop {
        tokio::select! {
            message = ws_rx.next() => {
                let Some(message) = message else { break };
                match message? {
                    Message::Text(text) => {
                        handle_control(
                            &args,
                            &http,
                            &out_tx,
                            &mut pending,
                            &mut active,
                            &done_tx,
                            &text,
                        ).await?;
                    }
                    Message::Binary(buf) => handle_body(&mut pending, &buf)?,
                    Message::Close(_) => break,
                    Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
                }
            }
            Some(stream_id) = done_rx.recv() => {
                active.remove(&stream_id);
            }
        }
    }

    for handle in active.into_values() {
        handle.abort();
    }
    writer.abort();
    Ok(())
}

#[derive(Debug)]
struct LocalRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

async fn handle_control(
    args: &ClientArgs,
    http: &reqwest::Client,
    out_tx: &mpsc::UnboundedSender<Message>,
    pending: &mut HashMap<StreamId, LocalRequest>,
    active: &mut HashMap<StreamId, tokio::task::AbortHandle>,
    done_tx: &mpsc::UnboundedSender<StreamId>,
    text: &str,
) -> Result<()> {
    match serde_json::from_str::<ControlFrame>(text)? {
        ControlFrame::RequestHead {
            stream_id,
            method,
            path,
            headers,
            ..
        } => {
            pending.insert(
                stream_id,
                LocalRequest {
                    method,
                    path,
                    headers,
                    body: Vec::new(),
                },
            );
        }
        ControlFrame::RequestEnd { stream_id } => {
            if let Some(request) = pending.remove(&stream_id) {
                let args = args.clone();
                let http = http.clone();
                let out_tx = out_tx.clone();
                let done_tx = done_tx.clone();
                let task = tokio::spawn(async move {
                    forward_local(args, http, out_tx, stream_id, request).await;
                    let _ = done_tx.send(stream_id);
                });
                active.insert(stream_id, task.abort_handle());
            }
        }
        ControlFrame::Cancel { stream_id } => {
            pending.remove(&stream_id);
            if let Some(handle) = active.remove(&stream_id) {
                handle.abort();
            }
        }
        frame => tracing::debug!(?frame, "client ignored unexpected control frame"),
    }
    Ok(())
}

fn handle_body(pending: &mut HashMap<StreamId, LocalRequest>, buf: &[u8]) -> Result<()> {
    let Some((stream_id, kind, payload)) = decode_body(buf) else {
        anyhow::bail!("invalid request body frame");
    };
    if kind != KIND_REQ_BODY {
        anyhow::bail!("unexpected request body kind {kind}");
    }
    if let Some(request) = pending.get_mut(&stream_id) {
        request.body.extend_from_slice(payload);
    }
    Ok(())
}

async fn forward_local(
    args: ClientArgs,
    http: reqwest::Client,
    out_tx: mpsc::UnboundedSender<Message>,
    stream_id: StreamId,
    request: LocalRequest,
) {
    let url = format!("http://127.0.0.1:{}{}", args.local_port, request.path);
    let method = request.method.parse::<Method>().unwrap_or(Method::GET);
    let mut builder = http.request(method, url).body(request.body);

    let marked = request
        .headers
        .iter()
        .any(|(name, _)| is_forwarding_header(name));
    for (name, value) in request.headers {
        if matches!(
            name.as_str(),
            "host" | "connection" | "content-length" | "transfer-encoding"
        ) {
            continue;
        }
        builder = builder.header(name, value);
    }
    // The gateway sees this client as a loopback peer; the forwarding header
    // tells it the request came from outside, so it does not get the trust
    // the gateway gives local processes. A caller cannot remove it.
    if !marked {
        builder = builder.header("forwarded", FORWARDED_MARK);
    }

    let result = async {
        let response = builder.send().await?;
        let status = response.status().as_u16();
        let headers = response_headers(response.headers());
        send_control(
            &out_tx,
            ControlFrame::ResponseHead {
                stream_id,
                status,
                headers,
            },
        )?;

        let mut body = response.bytes_stream();
        while let Some(chunk) = body.next().await {
            let chunk = chunk?;
            out_tx
                .send(Message::Binary(
                    encode_body(stream_id, KIND_RES_BODY, &chunk).into(),
                ))
                .map_err(|_| anyhow::anyhow!("server websocket writer closed"))?;
        }

        send_control(
            &out_tx,
            ControlFrame::ResponseEnd {
                stream_id,
                error: None,
            },
        )?;
        anyhow::Ok(())
    }
    .await;

    if let Err(err) = result {
        let _ = send_control(
            &out_tx,
            ControlFrame::ResponseHead {
                stream_id,
                status: 502,
                headers: vec![("content-type".to_string(), "text/plain".to_string())],
            },
        );
        let _ = out_tx.send(Message::Binary(
            encode_body(stream_id, KIND_RES_BODY, err.to_string().as_bytes()).into(),
        ));
        let _ = send_control(
            &out_tx,
            ControlFrame::ResponseEnd {
                stream_id,
                error: Some(err.to_string()),
            },
        );
    }
}

/// RFC 7239 obfuscated identifier for a caller whose address is unknown
/// here.
const FORWARDED_MARK: &str = "for=_rsclaw-tunnel";

fn is_forwarding_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "forwarded" | "x-forwarded-for" | "x-real-ip"
    )
}

fn response_headers(headers: &reqwest::header::HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            let name = name.as_str().to_ascii_lowercase();
            if matches!(name.as_str(), "connection" | "transfer-encoding") {
                return None;
            }
            Some((name, value.to_str().ok()?.to_string()))
        })
        .collect()
}

fn send_control(out_tx: &mpsc::UnboundedSender<Message>, frame: ControlFrame) -> Result<()> {
    out_tx
        .send(Message::Text(
            serde_json::to_string(&frame)
                .expect("serialize control frame")
                .into(),
        ))
        .map_err(|_| anyhow::anyhow!("server websocket writer closed"))
}

fn tunnel_url(server: &str) -> String {
    let base = server.trim_end_matches('/');
    if base.ends_with("/_tunnel") {
        base.to_string()
    } else {
        format!("{base}/_tunnel")
    }
}
