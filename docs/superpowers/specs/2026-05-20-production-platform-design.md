# rsclaw-tunnel Production Platform Design

## Goal

Make `rsclaw-tunnel` a production-ready, self-hosted A2A reverse tunnel:
public peers reach a public rendezvous server, while private rsclaw gateways
remain behind NAT and keep only outbound WebSocket connections open.

The production target includes multi-tenant routing, HTTP and SSE streaming,
edge authentication, rate limiting, resource limits, operational stats,
graceful shutdown, deployment artifacts, and integration tests.

## Scope

In scope:

- One binary with `server` and `client` subcommands.
- Server-side WebSocket registration at `/_tunnel`.
- Public HTTP routing at `/{tunnel_id}/*path`.
- Multiple simultaneous tunnels, one active client connection per tunnel.
- Full-duplex request and response body streaming over one multiplexed WS.
- SSE pass-through without buffering.
- Registration token validation for tunnel clients.
- Edge A2A bearer/API-key filtering before forwarding requests.
- Per-tunnel and per-RPC-method rate limiting.
- Resource limits for streams, frames, request bodies, and drain timeouts.
- JSON admin stats endpoint.
- Systemd, Docker, and deployment documentation.
- Unit and integration tests that exercise production behavior.

Out of scope:

- Native TLS termination. The binary stays behind Caddy, nginx, or another TLS
  terminator.
- DDoS mitigation. Operators should place the service behind appropriate edge
  protection.
- Durable stream resumption after client reconnect.
- Encrypted payloads beyond TLS in transit and A2A-level authentication.

## Architecture

The binary keeps the current two-mode shape:

- `server` owns public HTTP routing, WS rendezvous, tunnel registry,
  authentication, rate limiting, stats, and graceful shutdown.
- `client` owns the long-lived WS connection and forwards requests into the
  local rsclaw gateway with reqwest.
- `protocol` owns stable wire frames, version negotiation, and body-frame
  encode/decode helpers.

New focused modules:

- `config`: parsed server/client settings with validation.
- `registry`: tunnel connection registry and stream allocation.
- `stream`: per-request channels and response coordination.
- `rate_limit`: token-bucket limiters by tunnel and RPC method.
- `admin`: stats snapshot types and route handlers.

This keeps `server.rs` and `client.rs` as orchestration layers instead of
becoming large state containers.

## Protocol

The existing control-frame model remains:

- Text WS frames carry JSON `ControlFrame` values.
- Binary WS frames carry `[stream_id u32 BE][kind u8][payload]`.
- Server allocates `stream_id`.
- Client echoes the same `stream_id` on every response frame.
- `Hello` includes `protocol_version`, `tunnel_id`, and optional bearer token.
- Mismatched protocol versions are rejected during handshake.

Protocol additions:

- Strict body-frame kind validation.
- Error text in `ResponseEnd` maps to 502 at the public edge if no response
  head has been sent.
- `Cancel` is sent when either side abandons a stream.

## Public Request Flow

1. Public caller sends `/{tunnel_id}/...`.
2. Server looks up the active tunnel.
3. Server applies edge A2A auth for that tunnel.
4. Server parses JSON-RPC method when the request body is small JSON for
   `/api/v1/a2a`.
5. Server checks per-tunnel and per-method rate limits.
6. Server opens a stream, sends `RequestHead`, forwards request body chunks,
   then sends `RequestEnd`.
7. Client forwards the request to `http://127.0.0.1:{local_port}{path}`.
8. Client streams the local response back as `ResponseHead`, `ResponseBody`,
   and `ResponseEnd`.
9. Server streams chunks to the public caller.

SSE responses use the same path. No layer buffers the full response.

## Authentication

Two separate authentication layers are required:

- Registration auth protects `/_tunnel` from unauthorized clients.
- Edge A2A auth protects private rsclaw gateways from invalid public callers.

For this implementation, configuration is static and reloads only on process
restart. The server accepts:

- `--register-tokens` / `RSCLAW_TUNNEL_REGISTER_TOKENS`
- `--a2a-auth-file` / `RSCLAW_TUNNEL_A2A_AUTH_FILE`

The A2A auth file is JSON:

```json
{
  "tunnels": {
    "alice-prod": {
      "bearer_tokens": ["agent-public-token"],
      "api_keys": ["agent-api-key"]
    }
  }
}
```

If a tunnel is absent from the auth file, it is open. If present with token
lists, a matching `Authorization: Bearer ...` or `X-API-Key` is required.

## Rate Limiting

Rate limits are in-memory token buckets:

- Global per-tunnel request limit.
- Optional per-RPC-method limit.

Initial CLI settings:

- `--requests-per-minute-per-tunnel`
- `--requests-per-minute-per-method`

When a bucket is empty, the server returns `429 Too Many Requests` with
`Retry-After: 1`.

## Resource Limits

Server defaults:

- `max_streams_per_tunnel`: 256
- `max_request_body_bytes`: 16 MiB
- `max_ws_message_bytes`: 1 MiB
- `shutdown_grace_seconds`: 15

When a tunnel reaches concurrent stream capacity, new requests return 503.
When a request body exceeds the configured limit, the public request returns
413 and the stream is canceled.

## Observability

`/_admin/stats` returns JSON with:

- server id
- connected tunnels
- active streams
- total public requests
- total completed responses
- auth rejects
- rate-limit rejects
- unknown tunnel rejects
- client disconnects

The route is intended to sit behind private network controls or reverse-proxy
auth in production.

## Deployment

Deployment artifacts include:

- Hardened systemd server unit.
- Client systemd unit template.
- Dockerfile for OCI builds.
- Usage docs for config, auth file, Caddy reverse proxy, health checks, and
  smoke tests.

The binary still speaks plain HTTP/WS internally.

## Testing

Required verification:

- `cargo test`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo build --release`

Tests cover:

- protocol serde and binary body frame round trips
- version mismatch rejection
- auth allow/missing/invalid/open behavior
- token bucket behavior
- server/client end-to-end GET forwarding
- JSON-RPC POST forwarding
- SSE chunk streaming
- unauthorized registration rejection
- unknown tunnel response
- rate-limit response

