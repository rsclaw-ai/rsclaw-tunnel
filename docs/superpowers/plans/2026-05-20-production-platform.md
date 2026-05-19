# Production Platform Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn `rsclaw-tunnel` from scaffold into a production-grade multi-tenant A2A reverse tunnel.

**Architecture:** Keep one Rust binary with `server` and `client` modes. Add focused modules for config, tunnel registry, stream coordination, auth configuration, rate limiting, and admin stats; keep protocol frames stable and test-covered.

**Tech Stack:** Rust 2024, tokio, axum, tokio-tungstenite, reqwest, serde, tower-http, clap.

---

## File Structure

- Modify `Cargo.toml`: add small runtime dependencies needed for streaming, HTTP body utilities, constant-time compare, URL parsing, and test helpers.
- Modify `src/protocol.rs`: add protocol tests and strict binary-frame decoding.
- Modify `src/auth.rs`: implement static A2A auth config and constant-time token checks.
- Create `src/rate_limit.rs`: token bucket limiter for tunnel and RPC-method buckets.
- Create `src/config.rs`: validated server and client settings derived from CLI args.
- Create `src/registry.rs`: tunnel registry, per-tunnel stream counts, and stats counters.
- Create `src/stream.rs`: request/response channel types shared by server and client.
- Create `src/admin.rs`: stats snapshot and admin route handler.
- Modify `src/server.rs`: implement axum server, WS registration, public request routing, auth, limits, and stats.
- Modify `src/client.rs`: implement reconnecting WS client and local reqwest forwarding.
- Modify `src/main.rs`: wire new modules.
- Create `tests/integration.rs`: end-to-end server/client behavior against local mock rsclaw.
- Modify `README.md`, `docs/usage.md`, `docs/roadmap.md`, `deploy/README.md`: update status and production usage.
- Create `deploy/systemd/rsclaw-tunnel-client.service`: client-side unit template.
- Create `Dockerfile`: release image build.

## Tasks

### Task 1: Protocol, Auth, and Rate-Limit Foundations

**Files:**
- Modify: `Cargo.toml`
- Modify: `src/protocol.rs`
- Modify: `src/auth.rs`
- Create: `src/rate_limit.rs`
- Modify: `src/main.rs`

- [ ] Write failing unit tests for protocol body decoding, control frame serde, auth outcomes, and token bucket exhaustion.
- [ ] Run `cargo test protocol auth rate_limit` and confirm tests fail because implementations are incomplete or modules are missing.
- [ ] Implement protocol validation, auth config parsing/checking, and rate limiter.
- [ ] Run `cargo test protocol auth rate_limit` and confirm tests pass.
- [ ] Run `cargo clippy --all-targets --all-features -- -D warnings` and fix warnings in touched foundations.

### Task 2: Registry, Config, and Admin Stats

**Files:**
- Create: `src/config.rs`
- Create: `src/registry.rs`
- Create: `src/stream.rs`
- Create: `src/admin.rs`
- Modify: `src/main.rs`
- Modify: `src/server.rs`
- Modify: `src/client.rs`

- [ ] Write failing tests for config validation, tunnel registration replacement, active stream accounting, and stats snapshots.
- [ ] Run targeted tests and confirm expected failures.
- [ ] Implement validated settings, shared stream messages, tunnel registry, and stats snapshots.
- [ ] Run targeted tests and confirm they pass.
- [ ] Run `cargo clippy --all-targets --all-features -- -D warnings` and fix warnings in touched modules.

### Task 3: Server and Client End-to-End Tunnel

**Files:**
- Modify: `src/server.rs`
- Modify: `src/client.rs`
- Modify: `tests/integration.rs`

- [ ] Write failing integration tests for unknown tunnel, unauthorized registration, GET forwarding, JSON-RPC POST forwarding, and SSE streaming.
- [ ] Run `cargo test --test integration` and confirm failures show missing runtime behavior.
- [ ] Implement server WS registration and public request routing.
- [ ] Implement client WS connection, local reqwest forwarding, response streaming, and reconnect backoff.
- [ ] Run `cargo test --test integration` and confirm it passes.
- [ ] Run `cargo test` and fix regressions.

### Task 4: Production Controls

**Files:**
- Modify: `src/server.rs`
- Modify: `src/client.rs`
- Modify: `src/rate_limit.rs`
- Modify: `tests/integration.rs`

- [ ] Write failing tests for edge A2A auth rejection, per-tunnel rate limit, per-method rate limit, body-size rejection, and admin stats counters.
- [ ] Run targeted integration tests and confirm expected failures.
- [ ] Implement the production controls in the request path.
- [ ] Run targeted integration tests and confirm they pass.
- [ ] Run `cargo test` and fix regressions.

### Task 5: Deployment and Documentation

**Files:**
- Modify: `README.md`
- Modify: `docs/usage.md`
- Modify: `docs/roadmap.md`
- Modify: `deploy/README.md`
- Modify: `deploy/systemd/rsclaw-tunnel-server.service`
- Create: `deploy/systemd/rsclaw-tunnel-client.service`
- Create: `Dockerfile`

- [ ] Update docs to remove scaffold status and document production configuration.
- [ ] Add client systemd unit and Dockerfile.
- [ ] Run `cargo test`.
- [ ] Run `cargo clippy --all-targets --all-features -- -D warnings`.
- [ ] Run `cargo build --release`.

