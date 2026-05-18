//! Client side — long-lived WS to the server, forwards each multiplexed
//! request into the local rsclaw gateway.
//!
//! Status: SCAFFOLD. Real implementation pending.
//!
//! Loop:
//!   1. WS connect to <server>/_tunnel
//!   2. Send `Hello { tunnel_id, bearer }`, await `HelloAck`
//!   3. For each inbound `RequestHead`:
//!        a. open reqwest request to http://127.0.0.1:<local_port><path>
//!        b. forward headers
//!        c. for each inbound `RequestBody` chunk, push to reqwest body
//!        d. await response, stream back via `ResponseHead` + `ResponseBody`+
//!           `ResponseEnd`
//!   4. SSE handling: `Content-Type: text/event-stream` → keep
//!      ResponseBody streaming until upstream closes
//!   5. Reconnect with backoff on WS drop

use anyhow::Result;
use clap::Args;

#[derive(Args, Debug)]
pub struct ClientArgs {
    /// WSS URL of the tunnel server.
    #[arg(long, env = "RSCLAW_TUNNEL_SERVER")]
    server: String,
    /// Tunnel id (becomes URL path prefix on the server side).
    #[arg(long, env = "RSCLAW_TUNNEL_ID")]
    tunnel_id: String,
    /// Bearer token used to authorize this client with the server (NOT
    /// the A2A bearer — that's between the public caller and the agent).
    #[arg(long, env = "RSCLAW_TUNNEL_TOKEN")]
    token: Option<String>,
    /// Local rsclaw gateway port. Default matches `rsclaw start`.
    #[arg(long, env = "RSCLAW_TUNNEL_LOCAL_PORT", default_value_t = 18888)]
    local_port: u16,
}

pub async fn run(args: ClientArgs) -> Result<()> {
    tracing::warn!(
        server = %args.server,
        tunnel_id = %args.tunnel_id,
        local_port = args.local_port,
        "rsclaw-tunnel client: SCAFFOLD ONLY — real implementation pending"
    );
    // TODO: WS connect + hello handshake + multiplexed forwarding.
    Ok(())
}
