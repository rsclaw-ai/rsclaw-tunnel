//! Server side — public HTTP edge + WS rendezvous registry.
//!
//! Status: SCAFFOLD. Two endpoints stubbed:
//!   - `/_tunnel`  — clients connect here over WS, register their tunnel_id
//!   - `/{tunnel_id}/*path` — public HTTP traffic, multiplexed onto the
//!                            registered WS connection
//!
//! Real implementation work (not yet wired):
//!   * tunnel registry keyed by tunnel_id → ws sink
//!   * stream-id allocator + per-stream channel maps
//!   * SSE pass-through (preserve chunked encoding all the way through)
//!   * A2A auth prefilter (bearer/X-API-Key validation at the edge)
//!   * per-RPC-method rate limiting
//!   * graceful disconnect handling (in-flight streams → 502 with retry hint)

use anyhow::Result;
use clap::Args;

#[derive(Args, Debug)]
pub struct ServerArgs {
    /// HTTP/WS listen address.
    #[arg(long, env = "RSCLAW_TUNNEL_LISTEN", default_value = "0.0.0.0:7777")]
    listen: String,
    /// Comma-separated bearer tokens that authorize clients to register
    /// a tunnel_id. Public-side A2A auth is separate (passed through
    /// after edge filtering).
    #[arg(long, env = "RSCLAW_TUNNEL_REGISTER_TOKENS")]
    register_tokens: Option<String>,
}

pub async fn run(args: ServerArgs) -> Result<()> {
    tracing::warn!(
        listen = %args.listen,
        "rsclaw-tunnel server: SCAFFOLD ONLY — real implementation pending"
    );
    // TODO: spin up the axum router with /_tunnel WS + dynamic path routing.
    // For now we exit immediately so CI sees the binary builds.
    Ok(())
}
