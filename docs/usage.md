# Usage

> Status: scaffold. CLI surface is final; `run()` is a no-op until the
> implementation lands.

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
```

Front the binary with a TLS terminator (nginx / caddy / cloudflared TLS
mode) — the binary speaks plain HTTP/WS internally so it can sit behind
the proxy that terminates TLS.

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
rsclaw-tunnel server --listen 127.0.0.1:7777

# Terminal 3 — start the tunnel client
rsclaw-tunnel client --server ws://127.0.0.1:7777 \
  --tunnel-id dev --token "" --local-port 19074

# Terminal 4 — hit the agent via the tunnel
curl http://127.0.0.1:7777/dev/.well-known/agent.json
```
