# Usage

`rsclaw-tunnel` is one binary with two long-running modes:

- `server`: public HTTP/WS rendezvous and A2A edge.
- `client`: outbound WS bridge that forwards into a local rsclaw gateway.

## Server (public VPS)

```bash
rsclaw-tunnel server \
  --listen 0.0.0.0:7777 \
  --register-tokens "secret-for-client-1,secret-for-client-2"
```

Env equivalents:

```bash
RSCLAW_TUNNEL_LISTEN=0.0.0.0:7777
RSCLAW_TUNNEL_REGISTER_TOKENS="t1,t2,t3"
RSCLAW_TUNNEL_A2A_AUTH_FILE=/etc/rsclaw-tunnel/a2a-auth.json
RSCLAW_TUNNEL_MAX_STREAMS_PER_TUNNEL=256
RSCLAW_TUNNEL_MAX_REQUEST_BODY_BYTES=16777216
RSCLAW_TUNNEL_REQUESTS_PER_MINUTE_PER_TUNNEL=600
RSCLAW_TUNNEL_REQUESTS_PER_MINUTE_PER_METHOD=120
```

Front the binary with a TLS terminator (nginx / caddy / cloudflared TLS
mode) — the binary speaks plain HTTP/WS internally so it can sit behind
the proxy that terminates TLS.

Production registration requires `--register-tokens`. For local-only
development without register tokens, pass `--allow-open-registration`
explicitly.

Optional edge A2A auth file:

```json
{
  "tunnels": {
    "alice-prod": {
      "bearer_tokens": ["public-a2a-bearer"],
      "api_keys": ["public-a2a-api-key"]
    }
  }
}
```

If a tunnel is absent from the file, public requests for that tunnel are
open and forwarded. If a tunnel is present, callers must provide either
`Authorization: Bearer ...` or `X-API-Key: ...`.

## Client (behind NAT, alongside rsclaw)

```bash
RUST_LOG=info rsclaw-tunnel client \
  --server wss://tunnel.example.com:7777 \
  --tunnel-id alice-prod \
  --token secret-for-client-1 \
  --local-port 18888
```

Env equivalents:

```bash
RSCLAW_TUNNEL_SERVER=wss://tunnel.example.com:7777
RSCLAW_TUNNEL_ID=alice-prod
RSCLAW_TUNNEL_TOKEN=secret-for-client-1
RSCLAW_TUNNEL_LOCAL_PORT=18888
```

Run as a systemd / launchd service so it auto-restarts on reboot.

## A2A peers point here

Once a tunnel is up, public A2A peers configure their rsclaw with the
tunnel URL:

```json5
{
  agents: {
    a2a: [
      {
        id: "alice",
        url: "https://tunnel.example.com/alice-prod",
        auth_token: "${ALICE_BEARER}",
      },
    ],
  },
}
```

The agent's A2A bearer (`auth_token`) is *separate* from the tunnel's
register token. Tunnel auth secures the rendezvous channel; A2A auth
secures the per-agent protocol. Both must be set in production.

## Local dev (single machine)

For loopback testing without a real VPS:

```bash
# Terminal 1 — start a local rsclaw gateway
rsclaw --profile a2atest gateway run

# Terminal 2 — start the tunnel server
rsclaw-tunnel server --listen 127.0.0.1:7777 --allow-open-registration

# Terminal 3 — start the tunnel client
rsclaw-tunnel client --server ws://127.0.0.1:7777 \
  --tunnel-id dev --token "" --local-port 19074

# Terminal 4 — hit the agent via the tunnel
curl http://127.0.0.1:7777/dev/.well-known/agent.json
```

## Admin stats

```bash
curl http://127.0.0.1:7777/_admin/stats
```

The endpoint returns connected tunnels, active streams, request totals,
auth rejects, rate-limit rejects, unknown tunnel rejects, and client
disconnects. Put it behind reverse-proxy auth or private networking in
production.
