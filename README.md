# rsclaw-tunnel

A2A-aware reverse tunnel: expose a behind-NAT [rsclaw](https://github.com/rsclaw-ai/rsclaw)
gateway to the public internet via a self-hosted rendezvous server.

Cloudflare Tunnel covers 95% of use cases for free — `rsclaw-tunnel` is
for the other 5%: domestic-China deployments, full-data-control
compliance, multi-tenant A2A platforms, and A2A protocol-aware edge
filtering / per-method rate limiting.

## Status

Production-oriented MVP. The binary runs a real multi-tenant rendezvous
server and a reconnecting tunnel client. It supports HTTP forwarding,
SSE pass-through, registration tokens, edge A2A bearer/API-key filtering,
per-tunnel and per-RPC-method in-memory rate limits, request body limits,
admin stats, systemd units, and Docker builds.

## Documentation

- [`docs/design.md`](docs/design.md) — wire protocol, multiplexing, SSE handling
- [`docs/usage.md`](docs/usage.md) — CLI flags + env vars; server + client setup
- [`docs/why.md`](docs/why.md) — when to pick this over Cloudflare Tunnel / ngrok / Tailscale
- [`docs/roadmap.md`](docs/roadmap.md) — phased implementation plan
- [`deploy/README.md`](deploy/README.md) — staging deploy pipeline (rsync + cargo build + systemd unit)

## Quick Taste

Server side (public VPS):

```bash
rsclaw-tunnel server --listen 0.0.0.0:7777 \
                    --register-tokens "secret-1,secret-2"
```

Client side (behind NAT, alongside rsclaw):

```bash
rsclaw-tunnel client --server wss://tunnel.example.com:7777 \
                    --tunnel-id alice-prod \
                    --token secret-1 \
                    --local-port 18888
```

A2A peers configure rsclaw to reach the tunnel:

```json5
{
  agents: {
    a2a: [
      { id: "alice",
        url: "https://tunnel.example.com/alice-prod",
        auth_token: "${ALICE_BEARER}" },
    ],
  },
}
```

## License

MIT OR Apache-2.0
