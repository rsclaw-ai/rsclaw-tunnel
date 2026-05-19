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
use std::collections::HashMap;

use anyhow::Context;
use serde::Deserialize;

/// Token lookup result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AuthConfig {
    #[serde(default)]
    tunnels: HashMap<String, TunnelAuth>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TunnelAuth {
    #[serde(default)]
    bearer_tokens: Vec<String>,
    #[serde(default)]
    api_keys: Vec<String>,
}

impl AuthConfig {
    pub fn from_json(json: &str) -> anyhow::Result<Self> {
        serde_json::from_str(json).context("parse A2A auth config")
    }

    pub fn check(
        &self,
        tunnel_id: &str,
        bearer: Option<&str>,
        api_key: Option<&str>,
    ) -> AuthOutcome {
        let Some(tunnel) = self.tunnels.get(tunnel_id) else {
            return AuthOutcome::OpenTunnel;
        };

        if bearer.is_none() && api_key.is_none() {
            return AuthOutcome::MissingToken;
        }

        if let Some(bearer) = bearer
            && tunnel
                .bearer_tokens
                .iter()
                .any(|candidate| constant_time_eq(candidate.as_bytes(), bearer.as_bytes()))
        {
            return AuthOutcome::Allow;
        }

        if let Some(api_key) = api_key
            && tunnel
                .api_keys
                .iter()
                .any(|candidate| constant_time_eq(candidate.as_bytes(), api_key.as_bytes()))
        {
            return AuthOutcome::Allow;
        }

        AuthOutcome::InvalidToken
    }
}

pub fn check_a2a_auth(tunnel_id: &str, bearer: Option<&str>, api_key: Option<&str>) -> AuthOutcome {
    AuthConfig::default().check(tunnel_id, bearer, api_key)
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let max_len = left.len().max(right.len());
    let mut diff = left.len() ^ right.len();

    for i in 0..max_len {
        let l = left.get(i).copied().unwrap_or(0);
        let r = right.get(i).copied().unwrap_or(0);
        diff |= usize::from(l ^ r);
    }

    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_tunnel_is_open() {
        let config = AuthConfig::default();
        assert_eq!(config.check("dev", None, None), AuthOutcome::OpenTunnel);
    }

    #[test]
    fn configured_tunnel_requires_a_token() {
        let config = AuthConfig::from_json(
            r#"{"tunnels":{"alice":{"bearer_tokens":["bearer-1"],"api_keys":["key-1"]}}}"#,
        )
        .expect("parse auth config");

        assert_eq!(config.check("alice", None, None), AuthOutcome::MissingToken);
        assert_eq!(
            config.check("alice", Some("wrong"), None),
            AuthOutcome::InvalidToken
        );
        assert_eq!(
            config.check("alice", Some("bearer-1"), None),
            AuthOutcome::Allow
        );
        assert_eq!(
            config.check("alice", None, Some("key-1")),
            AuthOutcome::Allow
        );
    }
}
