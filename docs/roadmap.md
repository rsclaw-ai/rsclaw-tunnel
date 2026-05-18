# Roadmap

Phases land incrementally. Each phase is independently shippable —
deferred phases don't block earlier ones from being useful.

## Phase 1 — protocol pinning (current)

- [x] CLI shape final (`server` / `client` subcommands + env vars)
- [x] Wire frame types defined in `src/protocol.rs`
- [x] Binary builds, `--help` works
- [ ] Integration test: round-trip every `ControlFrame` variant
      through serde_json
- [ ] Integration test: `encode_body` / `decode_body` symmetry
- [ ] Version handshake mismatch test

## Phase 2 — single-tenant happy path

- [ ] Server accepts one WS client, registers `tunnel_id`
- [ ] Public HTTP request → multiplex into WS → forward to local
      gateway → response chunks back → public response
- [ ] Reqwest streaming on the client side (no full-body buffering)
- [ ] Smoke test: GET `/<tunnel_id>/.well-known/agent.json` lands
      on the local rsclaw and gets the AgentCard back
- [ ] Smoke test: POST a JSON-RPC `SendMessage`, get a Task back

## Phase 3 — streaming

- [ ] SSE pass-through (`Content-Type: text/event-stream`)
- [ ] `SendStreamingMessage` end-to-end test against a real rsclaw
- [ ] `SubscribeToTask` works after the originating client disconnects
- [ ] Cancel propagation: client closes mid-SSE → `Cancel` frame →
      server tears the public response down

## Phase 4 — multi-tenant + auth

- [ ] Per-tunnel `tunnel_id` registry in the server
- [ ] URL routing: `/{tunnel_id}/api/v1/a2a` and
      `/{tunnel_id}/.well-known/agent.json`
- [ ] Optional subdomain routing (`<tunnel_id>.tunnel.example.com`)
- [ ] Register-token validation on the `Hello` frame
- [ ] Edge A2A auth prefilter (`src/auth.rs`): per-tunnel
      bearer/api-key allow-list, reject at edge before forwarding

## Phase 5 — rate limiting

- [ ] Global rate limit (requests/sec) per tunnel
- [ ] Per-RPC-method rate limit (e.g. `SendMessage` 100/min,
      `CancelTask` unlimited)
- [ ] Surface 429 with `Retry-After` honoring the bucket refill rate

## Phase 6 — observability

- [ ] `/_admin/stats` JSON endpoint: connected clients, active
      streams, requests-per-method-per-tunnel
- [ ] Per-stream tracing spans
- [ ] Failed-push counter for downstream auditing

## Phase 7 — production hardening

- [ ] Graceful shutdown (drain in-flight streams)
- [ ] Connection limits (max streams per tunnel, max bandwidth)
- [ ] Memory pressure backoff (when N streams pending, slow ACK rate)
- [ ] Systemd / launchd service files
- [ ] Docker / OCI image

## Out of scope (forever)

- WebRTC P2P — see `docs/why.md`
- TLS termination (use caddy / nginx / cloudflared in front)
- DDoS protection (use a CDN in front)
- Native message-level encryption — A2A bearer + TLS in transit is
  enough; e2e payload encryption is the caller's responsibility
