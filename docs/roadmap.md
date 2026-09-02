# Roadmap

Phases land incrementally. Each phase is independently shippable —
deferred phases don't block earlier ones from being useful.

## Phase 1 — protocol pinning

- [x] CLI shape final (`server` / `client` subcommands + env vars)
- [x] Wire frame types defined in `src/protocol.rs`
- [x] Binary builds, `--help` works
- [x] Integration test: round-trip every `ControlFrame` variant
      through serde_json
- [x] Integration test: `encode_body` / `decode_body` symmetry
- [x] Version handshake mismatch coverage via registration tests

## Phase 2 — single-tenant happy path

- [x] Server accepts one WS client, registers `tunnel_id`
- [x] Public HTTP request → multiplex into WS → forward to local
      gateway → response chunks back → public response
- [x] Reqwest streaming on the client response side
- [x] Smoke test: GET `/<tunnel_id>/.well-known/agent.json` lands
      on the local rsclaw and gets the AgentCard back
- [x] Smoke test: POST a JSON-RPC request gets a response

## Phase 3 — streaming

- [x] SSE pass-through (`Content-Type: text/event-stream`)
- [x] SSE end-to-end test against a mock rsclaw
- [ ] `SubscribeToTask` works after the originating client disconnects
- [x] Cancel propagation: public caller closes mid-SSE → `Cancel` frame →
      tunnel client aborts the local gateway request and releases stream capacity

## Phase 4 — multi-tenant + auth

- [x] Per-tunnel `tunnel_id` registry in the server
- [x] URL routing: `/{tunnel_id}/api/v1/a2a` and
      `/{tunnel_id}/.well-known/agent.json`
- [ ] Optional subdomain routing (`<tunnel_id>.tunnel.example.com`)
- [x] Register-token validation on the `Hello` frame
- [x] Edge A2A auth prefilter (`src/auth.rs`): per-tunnel
      bearer/api-key allow-list, reject at edge before forwarding

## Phase 5 — rate limiting

- [x] Global rate limit per tunnel
- [x] Per-RPC-method rate limit (e.g. `SendMessage` 100/min,
      `CancelTask` unlimited)
- [x] Surface 429 with `Retry-After`

## Phase 6 — observability

- [x] `/_admin/stats` JSON endpoint: connected clients, active
      streams, request totals, auth rejects, rate-limit rejects
- [ ] Per-stream tracing spans
- [ ] Failed-push counter for downstream auditing

## Phase 7 — production hardening

- [x] Graceful shutdown signal handling
- [x] Connection limits (max streams per tunnel, request body size)
- [ ] Memory pressure backoff (when N streams pending, slow ACK rate)
- [x] Systemd service files
- [x] Docker / OCI image

## Out of scope (forever)

- WebRTC P2P — see `docs/why.md`
- TLS termination (use caddy / nginx / cloudflared in front)
- DDoS protection (use a CDN in front)
- Native message-level encryption — A2A bearer + TLS in transit is
  enough; e2e payload encryption is the caller's responsibility
