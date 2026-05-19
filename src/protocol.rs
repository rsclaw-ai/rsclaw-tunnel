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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_frames_round_trip_through_json() {
        let frames = vec![
            ControlFrame::Hello {
                protocol_version: PROTOCOL_VERSION,
                tunnel_id: "alice-prod".to_string(),
                bearer: Some("register-token".to_string()),
            },
            ControlFrame::HelloAck {
                protocol_version: PROTOCOL_VERSION,
                server_id: "server-1".to_string(),
            },
            ControlFrame::RequestHead {
                stream_id: 7,
                method: "POST".to_string(),
                path: "/api/v1/a2a".to_string(),
                headers: vec![("content-type".to_string(), "application/json".to_string())],
                rpc_method: Some("message/send".to_string()),
            },
            ControlFrame::RequestEnd { stream_id: 7 },
            ControlFrame::ResponseHead {
                stream_id: 7,
                status: 200,
                headers: vec![("content-type".to_string(), "text/event-stream".to_string())],
            },
            ControlFrame::ResponseEnd {
                stream_id: 7,
                error: None,
            },
            ControlFrame::Cancel { stream_id: 7 },
        ];

        for frame in frames {
            let json = serde_json::to_string(&frame).expect("serialize frame");
            let decoded: ControlFrame = serde_json::from_str(&json).expect("deserialize frame");
            assert_eq!(decoded, frame);
        }
    }

    #[test]
    fn binary_body_frames_round_trip() {
        let payload = b"hello body";
        let encoded = encode_body(42, KIND_REQ_BODY, payload);
        let decoded = decode_body(&encoded).expect("valid body frame");

        assert_eq!(decoded.0, 42);
        assert_eq!(decoded.1, KIND_REQ_BODY);
        assert_eq!(decoded.2, payload);
    }

    #[test]
    fn short_binary_body_frame_is_rejected() {
        assert_eq!(decode_body(&[0, 1, 2, 3]), None);
    }
}
