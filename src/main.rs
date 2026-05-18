//! rsclaw-tunnel — A2A-aware reverse tunnel.
//!
//! Two modes share one binary:
//!   `rsclaw-tunnel server …`  — public rendezvous + HTTP edge
//!   `rsclaw-tunnel client …`  — connects to a server, forwards into local 18888
//!
//! See README.md for the design overview.

use anyhow::Result;
use clap::{Parser, Subcommand};

mod auth;
mod client;
mod protocol;
mod server;

#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the public-facing tunnel server (the rendezvous).
    Server(server::ServerArgs),
    /// Connect to a tunnel server and bridge into a local rsclaw gateway.
    Client(client::ClientArgs),
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_target(false)
        .init();
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Server(a) => server::run(a).await,
        Cmd::Client(a) => client::run(a).await,
    }
}
