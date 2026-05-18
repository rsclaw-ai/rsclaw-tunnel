# rsclaw-tunnel design

## Topology

```
┌──────────────────────┐         ┌────────────────────────────┐         ┌──────────────────────┐
│  rsclaw gateway      │  WS     │  rsclaw-tunnel server      │  HTTP   │  remote A2A peer     │
│  (behind NAT)        │ ──────► │  (public rendezvous)        │ ◄─────► │  agents.a2a[].url    │
│  outbound long conn  │         │  per-tunnel routing +       │         │  hits the public URL │
│                      │         │  edge auth + rate limit     │         │                      │
└──────────────────────┘         └────────────────────────────┘         └──────────────────────┘
```

The agent stays behind NAT (no inbound ports needed). `rsclaw-tunnel client`
runs alongside the agent, opens one outbound WS to the public server,
and forwards inbound HTTP traffic into `127.0.0.1:18888`.

The server listens publicly on TLS-terminated HTTPS (HTTP+WS) and routes
each request by `tunnel_id` (URL path prefix or subdomain) to the
corresponding client's WS connection.

## Wire protocol

One WS per client. HTTP requests from the public side multiplexed inside
it. Each request gets a fresh `stream_id`; both sides exchange `Frame`s
tagged with that id.

### Frame transports

Control frames are JSON inside text WS frames. Body chunks are binary
WS frames with a 5-byte preamble:

```
[stream_id u32 BE][kind u8][...payload]

kind 0x00  request body chunk
kind 0x01  response body chunk
```

This split keeps control parsing debuggable (you can read JSON in a
network sniffer) while letting body chunks flow straight through
without base64 round-trips — critical for SSE streams and large file
uploads.

### Control frames

| Frame | Direction | Purpose |
|---|---|---|
| `Hello { protocol_version, tunnel_id, bearer }` | client → server | Initial handshake; server validates bearer against its register-token list |
| `HelloAck { protocol_version, server_id }` | server → client | Handshake accepted; tunnel is open |
| `RequestHead { stream_id, method, path, headers, rpc_method? }` | server → client | A public HTTP request started; client should open a forward to the local gateway. `rpc_method` is parsed when path == `/api/v1/a2a` and body is JSON-RPC, so logging + rate limiting don't have to re-parse |
| `RequestEnd { stream_id }` | server → client | No more request body chunks for this stream |
| `ResponseHead { stream_id, status, headers }` | client → server | Local gateway responded; server should start a public-side response |
| `ResponseEnd { stream_id, error? }` | client → server | Body fully delivered. `error` is set when the client surfaces a structured failure (local rsclaw unreachable, parse error, etc.) so the server can map to the right HTTP status |
| `Cancel { stream_id }` | either direction | Upstream gave up (public peer closed, or local gateway crashed); other side aborts the stream |

### Versioning

`PROTOCOL_VERSION` in `src/protocol.rs` is bumped on every wire-shape
change. Mismatched versions reject at the `Hello` handshake.

## Multiplexing rules

- One outbound WS connection per client; no per-request connection.
- Server allocates `stream_id` (monotonic u32 per connection).
- Client must echo the same `stream_id` on every response frame.
- Streams are independent — `SendStreamingMessage` SSE stays open for
  minutes while other RPC requests on the same WS finish in
  milliseconds; head-of-line blocking is avoided by interleaving frames.
- Maximum concurrent streams per WS: tunable (default 256). Server
  rejects new requests with HTTP 503 when saturated.

## SSE pass-through

A2A `SendStreamingMessage` and `SubscribeToTask` return SSE
(`Content-Type: text/event-stream`). The client must NOT buffer the
response — every chunk arriving from the local gateway is immediately
sent as a `ResponseBody` body frame, and the server pipes those into
the public-side HTTP response stream.

Connection lifetime: SSE streams hold the `stream_id` open until the
gateway closes its end OR the public peer disconnects. On either
event, both sides see `Cancel { stream_id }` and clean up.

## Reconnect semantics

- Client side: on WS drop, exponential backoff (1s, 2s, 4s, 8s, capped
  at 60s). Re-`Hello` on reconnect with the same `tunnel_id`.
- Server side: on client disconnect, all in-flight streams for that
  tunnel get 502 with `Retry-After: <backoff>`. Once the client
  reconnects, new traffic resumes — old streams are not resumed across
  the gap (they'd need application-layer idempotency the agent doesn't
  provide).

## Push notifications

A2A push notifications go OUTBOUND from the agent to subscriber URLs.
That traffic never goes through the tunnel — the agent's normal HTTP
client reaches the internet directly. The tunnel only handles INBOUND
public traffic.
