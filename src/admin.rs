use serde::Serialize;

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub server_id: String,
    pub connected_tunnels: usize,
    pub active_streams: usize,
    pub total_public_requests: u64,
    pub total_completed_responses: u64,
    pub auth_rejects: u64,
    pub rate_limit_rejects: u64,
    pub unknown_tunnel_rejects: u64,
    pub client_disconnects: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_default_is_empty() {
        let stats = StatsSnapshot::default();
        assert_eq!(stats.connected_tunnels, 0);
        assert_eq!(stats.total_public_requests, 0);
    }
}
