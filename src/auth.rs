//! Edge-side A2A auth prefilter.
//!
//! The public HTTP endpoint validates the incoming request's
//! `Authorization: Bearer …` or `X-API-Key: …` header against a
//! per-tunnel allowed list BEFORE forwarding into the tunnel — so a
//! token-storm attack against a known tunnel URL never reaches the
//! internal rsclaw gateway, and the agent doesn't burn CPU rejecting
//! requests.
//!
//! Status: SCAFFOLD. Storage backend (likely sqlite/redb keyed by
//! `tunnel_id`) and rotation API not yet wired.

/// Token lookup result.
pub enum AuthOutcome {
    /// Token matched a valid record for this tunnel.
    Allow,
    /// No token presented and the tunnel requires one.
    MissingToken,
    /// Token present but doesn't match any record.
    InvalidToken,
    /// Tunnel has no auth requirement (open / dev mode).
    OpenTunnel,
}

pub fn check_a2a_auth(_tunnel_id: &str, _bearer: Option<&str>, _api_key: Option<&str>) -> AuthOutcome {
    // TODO: load tunnel's allowed tokens from a backing store, do constant-
    // time compare against `bearer` / `api_key`. For MVP, accept everything
    // when the storage layer hasn't been initialised.
    AuthOutcome::OpenTunnel
}
