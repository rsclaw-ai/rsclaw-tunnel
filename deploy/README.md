# Deployment

Staging host: **`ai@ai-server:12222`** (Ubuntu 22.04, kernel 5.15, no GPU,
62 GB RAM — used as the public-facing tunnel server in early-stage
testing).

## One-shot deploy

```bash
./scripts/deploy.sh                  # rsync + remote `cargo build --release`
./scripts/deploy.sh --restart        # also `systemctl restart` (after unit installed)
./scripts/deploy.sh --install-unit   # first-time only: copy unit + enable
```

Override host/user/port:

```bash
./scripts/deploy.sh --host other-vps --port 22 --user deploy
```

## First-time setup on a new staging box

1. Provision a Linux host (this works on Ubuntu 22.04 LTS; should be
   fine on any distro with `systemd` + glibc ≥ 2.31).

2. As the deploy user (`ai` on `ai-server`), install Rust + base deps:

   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
   sudo apt-get install -y gcc make pkg-config ca-certificates
   ```

3. Make sure `~/.cargo/env` is sourced for non-interactive shells — by
   default it's only added to `~/.bashrc` for interactive sessions, but
   the deploy script needs it in non-TTY ssh. Either:

   - Add `[[ -f $HOME/.cargo/env ]] && source $HOME/.cargo/env` near
     the top of `~/.profile`, OR
   - The deploy script `source`s it explicitly — no host change needed.

4. From your dev machine:

   ```bash
   ./scripts/deploy.sh                  # sanity: builds + reports binary path
   ./scripts/deploy.sh --install-unit   # copies the systemd unit
   ```

5. Customise the unit per-host (port, register tokens) via an override:

   ```bash
   ssh ai@ai-server
   sudo systemctl edit rsclaw-tunnel-server.service
   ```

   ```
   [Service]
   Environment=RSCLAW_TUNNEL_REGISTER_TOKENS=tok-1,tok-2,tok-3
   Environment=RSCLAW_TUNNEL_LISTEN=0.0.0.0:7777
   ```

6. Start it:

   ```bash
   sudo systemctl start rsclaw-tunnel-server.service
   sudo systemctl status rsclaw-tunnel-server.service
   journalctl -u rsclaw-tunnel-server -f
   ```

## What's NOT in here

- **TLS termination** — the binary speaks plain HTTP/WS. Front it with
  `caddy` (auto Let's Encrypt) or `nginx` for TLS. Sample `caddy`
  block:

  ```
  tunnel.example.com {
      reverse_proxy 127.0.0.1:7777
      # WS upgrade is auto-handled by caddy
  }
  ```

- **Firewall rules** — open `7777/tcp` (or whatever you bind) on the
  cloud-provider security group / `ufw`.

- **TLS cert + DNS** — set up before the first real A2A peer connects.

## Status (May 2026)

Binary builds + runs `--help` cleanly on `ai-server`. `server::run`
and `client::run` are stubs (print warning, exit). Full implementation
lands per [`docs/roadmap.md`](../docs/roadmap.md) — protocol pinning →
single-tenant happy path → SSE pass-through → multi-tenant → rate
limiting → observability → production hardening.

The deploy pipeline is in place now so each phase can be deployed for
staging tests as it lands, rather than building deployment + protocol
in parallel.
