//! Wire frames between rsclaw-tunnel server and rsclaw-tunnel client.
//!
//! Single WebSocket connection per client; HTTP requests from public traffic
//! are multiplexed inside it. Each request gets a fresh `stream_id`; both
//! sides exchange `Frame`s tagged with that id.
//!
//! Frames are serialised as JSON for the control-plane parts and raw binary
//! WS frames for body chunks. Keeping bodies binary avoids base64 round-trips
//! for large file uploads / SSE streams.
//!
//! Frame kinds:
//!
//! | server → client (inbound public request → forward to local agent) |
//! | --- |
//! | `RequestHead`   request line + headers, opens a new stream |
//! | `RequestBody`   request body chunk (or empty `end_stream` to close request body) |
//! | `Cancel`        upstream gave up; client should abort its forward |
//!
//! | client → server (response from local agent → relay to public peer) |
//! | --- |
//! | `ResponseHead`  status + headers |
//! | `ResponseBody`  body chunk |
//! | `ResponseEnd`   final marker, optional trailer |
//! | `Error`         client-side failure (local agent unreachable, parse error, etc.) |
//!
//! Stream-id allocation is the server's responsibility. Client must echo
//! the same id on every response frame.
//!
//! All control frames are JSON wrapped in a `text` WS frame for
//! debuggability; binary WS frames are reserved for `RequestBody`/`ResponseBody`
//! payloads (a 5-byte preamble `[stream_id u32 BE][kind u8]` lets the
//! receiver dispatch without parsing JSON).
//!
//! TODO(MVP): pin this protocol via integration tests + version-handshake frame.

use serde::{Deserialize, Serialize};

pub type StreamId = u32;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlFrame {
    Hello {
        protocol_version: u32,
        tunnel_id: String,
        bearer: Option<String>,
    },
    HelloAck {
        protocol_version: u32,
        server_id: String,
    },
    RequestHead {
        stream_id: StreamId,
        method: String,
        path: String,
        /// HTTP headers as (name, value) pairs. Lowercased keys, trimmed values.
        headers: Vec<(String, String)>,
        /// JSON-RPC method name parsed from body, when the request is to
        /// `/api/v1/a2a` and body is JSON-RPC. Lets the client log + the
        /// server pick rate-limit buckets without re-parsing.
        rpc_method: Option<String>,
    },
    RequestEnd {
        stream_id: StreamId,
    },
    ResponseHead {
        stream_id: StreamId,
        status: u16,
        headers: Vec<(String, String)>,
    },
    ResponseEnd {
        stream_id: StreamId,
        /// Set when the client surfaces a structured error (e.g. local
        /// rsclaw gateway connection refused). Server uses this to map to
        /// the right HTTP status without inventing one.
        error: Option<String>,
    },
    Cancel {
        stream_id: StreamId,
    },
}

/// Binary-frame preamble: `[stream_id u32 BE][kind u8][...payload]`.
/// kind=0 → request body chunk, kind=1 → response body chunk.
pub const KIND_REQ_BODY: u8 = 0;
pub const KIND_RES_BODY: u8 = 1;

pub fn encode_body(stream_id: StreamId, kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(5 + payload.len());
    buf.extend_from_slice(&stream_id.to_be_bytes());
    buf.push(kind);
    buf.extend_from_slice(payload);
    buf
}

pub fn decode_body(buf: &[u8]) -> Option<(StreamId, u8, &[u8])> {
    if buf.len() < 5 {
        return None;
    }
    let stream_id = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let kind = buf[4];
    Some((stream_id, kind, &buf[5..]))
}

pub const PROTOCOL_VERSION: u32 = 1;
