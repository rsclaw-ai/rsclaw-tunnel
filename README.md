# rsclaw-tunnel

A2A-aware reverse tunnel: expose a behind-NAT rsclaw gateway to the
public internet via a rendezvous server. Cloudflare Tunnel + frp + ngrok
exist already; rsclaw-tunnel's value is **A2A protocol depth**:

- **Edge auth prefilter** — public side validates A2A `Authorization: Bearer …` / `X-API-Key`
  BEFORE bytes cross the tunnel into the internal agent, so a token-storm
  on a known tunnel URL never burns internal CPU
- **JSON-RPC method-aware rate limiting** — `SendMessage` and `CancelTask`
  can have separate buckets; cancel never gets starved by send floods
- **Multi-tenant routing** — one server instance can host many agents,
  routed by `tunnel_id` in the URL path or subdomain
- **WS multiplex** — one long-lived client→server WS carries N concurrent
  HTTP requests, so a `SendStreamingMessage` SSE stream doesn't block
  unrelated traffic
- **Domestic-friendly** — deploy on a Chinese VPS for Chinese-mainland
  users without Cloudflare's intermittent GFW shaping
- **Full data control** — no third party in the path; audit logs and
  compliance traces stay on your infra

For users who don't need any of the above, **Cloudflare Tunnel is the
right answer** — it's free, globally edged, HTTPS-by-default, and zero
maintenance. Use rsclaw-tunnel when at least one of the four
differentiators above matters to your deployment.

## Status

**Scaffold only.** Binary builds, runs the two subcommands (`server` /
`client`), prints a warning, exits. No traffic actually flows yet.

The wire protocol and CLI surface are stabilising — see
`src/protocol.rs` for the multiplex frame design. Once the protocol is
pinned via integration tests, server + client implementations will
land incrementally.

## CLI shape (preview)

Server side (public VPS):

```bash
rsclaw-tunnel server \
  --listen 0.0.0.0:7777 \
  --register-tokens "secret-for-client-1,secret-for-client-2"
```

Client side (behind NAT, next to rsclaw):

```bash
RUST_LOG=info rsclaw-tunnel client \
  --server wss://tunnel.example.com:7777 \
  --tunnel-id alice-prod \
  --token secret-for-client-1 \
  --local-port 18888
```

Once connected, public traffic to
`https://tunnel.example.com/alice-prod/api/v1/a2a` and
`https://tunnel.example.com/alice-prod/.well-known/agent.json` is
forwarded into Alice's local `127.0.0.1:18888`. Add the same prefix
to Alice's A2A peers' `agents.a2a[].url` config.

## Why a new repo (vs folding into github-rsclaw or rsclaw-server)

- `rsclaw-server` is GPU-bound inference — different scaling and
  operational concerns from a network-bound tunnel. Mixing them means a
  tunnel DDoS can take inference down.
- `rsclaw` (the agent gateway) is end-user binary — bundling tunnel-server
  code into it would bloat what's distributed to every laptop user for a
  feature 99% of them never run.
- Separate repo + separate binary keeps the operational story clean: only
  operators who actually need to run a public rendezvous pull down
  `rsclaw-tunnel`.

## License

MIT OR Apache-2.0
