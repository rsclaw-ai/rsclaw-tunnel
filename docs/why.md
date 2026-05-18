# Why rsclaw-tunnel (when alternatives exist)

Cloudflare Tunnel, ngrok, frp, Tailscale, WireGuard — there's no
shortage of NAT-traversal tools. For most users **Cloudflare Tunnel is
the right answer**: free, globally edged, HTTPS-by-default, zero
maintenance.

Pick `rsclaw-tunnel` only when at least one of the following is true.

## When rsclaw-tunnel wins

### 1. Domestic deployment (China-mainland)

Cloudflare's edge nodes route through territories where GFW interferes
intermittently. For users behind 中国电信/联通/移动 ISPs, a self-hosted
tunnel on a domestic VPS (Aliyun / Tencent Cloud / Huawei Cloud) has
predictable latency that Cloudflare doesn't deliver.

### 2. Full data control / compliance

Cloudflare proxies all traffic — A2A message content, API keys, file
uploads — through their data centers. For compliance-sensitive
deployments (finance, healthcare, government), the audit trail
requirement is "we control the path end-to-end". Self-hosted is the
only option.

### 3. Multi-tenant A2A platform

Cloudflare Tunnel is one-tunnel-per-named-binding; named tunnels
require a Cloudflare account, DNS zone, and per-tunnel config.
`rsclaw-tunnel server` natively routes `tunnel.example.com/<id>/...` to
the right client, so one server can host hundreds of agents with
zero per-agent provisioning beyond issuing a register token.

### 4. A2A protocol-aware edge filtering

Cloudflare's WAF doesn't understand A2A's JSON-RPC method semantics.
`rsclaw-tunnel`:

- Parses incoming JSON-RPC bodies, attaches the method name to the
  forwarded request frame
- Lets you rate-limit per-method (`SendMessage` 100/min,
  `CancelTask` unlimited)
- Pre-validates the A2A `Authorization: Bearer …` / `X-API-Key` header
  at the edge against the per-tunnel allow-list — so a token-storm
  attack never reaches the internal agent

## When alternatives win

- **Hobby project / personal use** — Cloudflare Tunnel. No reason to
  run your own infra.
- **Same-LAN-only** — you don't need any tunnel; the agent's local
  port is reachable from same subnet.
- **Pure mesh / peer-to-peer agents** — Tailscale is a better fit;
  every agent becomes a peer with a stable IP without a central
  rendezvous.
- **Massive scale (millions req/sec)** — neither this nor Cloudflare
  free will hold; you need a CDN with proper provisioning.

## What rsclaw-tunnel is NOT

- A replacement for Cloudflare's DDoS protection. Put `rsclaw-tunnel`
  behind a basic provider-level WAF if you expect L7 attacks.
- A TLS terminator. Front it with caddy / nginx / cloudflared.
- A WebRTC P2P solution. The architecture is client-pull-from-server,
  not peer-to-peer hole-punching. (We considered WebRTC; the
  ICE/STUN/TURN complexity isn't worth it when most NAT scenarios
  end up needing a TURN relay anyway.)
