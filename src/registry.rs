use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tokio::sync::{Mutex, mpsc};

use crate::admin::StatsSnapshot;
use crate::protocol::StreamId;
use crate::stream::{OutboundFrame, PendingStream, ResponseHeadData, ResponseStream};

#[derive(Debug, Clone)]
pub struct TunnelSender {
    tx: mpsc::UnboundedSender<OutboundFrame>,
}

impl TunnelSender {
    pub fn new(tx: mpsc::UnboundedSender<OutboundFrame>) -> Self {
        Self { tx }
    }

    pub fn closed() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        drop(rx);
        Self { tx }
    }

    pub fn send(&self, frame: OutboundFrame) -> anyhow::Result<()> {
        self.tx
            .send(frame)
            .map_err(|_| anyhow::anyhow!("tunnel sender closed"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenStreamError {
    NotConnected,
    CapacityReached,
}

#[derive(Debug)]
pub struct OpenStream {
    pub stream_id: StreamId,
    pub tunnel_tx: TunnelSender,
    pub response: ResponseStream,
}

#[derive(Debug, Default)]
struct Counters {
    total_public_requests: u64,
    total_completed_responses: u64,
    auth_rejects: u64,
    rate_limit_rejects: u64,
    unknown_tunnel_rejects: u64,
    client_disconnects: u64,
}

#[derive(Debug)]
struct TunnelEntry {
    tx: TunnelSender,
    next_stream_id: StreamId,
    active_streams: HashSet<StreamId>,
    pending: HashMap<StreamId, PendingStream>,
}

#[derive(Debug)]
struct RegistryInner {
    tunnels: HashMap<String, TunnelEntry>,
    counters: Counters,
}

#[derive(Debug, Clone)]
pub struct Registry {
    inner: Arc<Mutex<RegistryInner>>,
    max_streams_per_tunnel: usize,
    server_id: String,
}

impl Registry {
    pub fn new(max_streams_per_tunnel: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(RegistryInner {
                tunnels: HashMap::new(),
                counters: Counters::default(),
            })),
            max_streams_per_tunnel,
            server_id: uuid::Uuid::new_v4().to_string(),
        }
    }

    /// Registers a tunnel id only when it is not already owned by an active
    /// connection. Replacing an entry would orphan in-flight streams and let a
    /// second client hijack another gateway's public route.
    pub async fn register(&self, tunnel_id: String, tx: TunnelSender) -> anyhow::Result<()> {
        let mut inner = self.inner.lock().await;
        if inner.tunnels.contains_key(&tunnel_id) {
            anyhow::bail!("tunnel id already connected");
        }
        inner.tunnels.insert(
            tunnel_id,
            TunnelEntry {
                tx,
                next_stream_id: 1,
                active_streams: HashSet::new(),
                pending: HashMap::new(),
            },
        );
        Ok(())
    }

    pub async fn unregister(&self, tunnel_id: &str) {
        let mut inner = self.inner.lock().await;
        if inner.tunnels.remove(tunnel_id).is_some() {
            inner.counters.client_disconnects += 1;
        }
    }

    pub async fn open_stream(&self, tunnel_id: &str) -> Result<OpenStream, OpenStreamError> {
        let mut inner = self.inner.lock().await;
        inner.counters.total_public_requests += 1;
        let Some(entry) = inner.tunnels.get_mut(tunnel_id) else {
            inner.counters.unknown_tunnel_rejects += 1;
            return Err(OpenStreamError::NotConnected);
        };

        if entry.active_streams.len() >= self.max_streams_per_tunnel {
            return Err(OpenStreamError::CapacityReached);
        }

        let stream_id = entry.next_stream_id;
        entry.next_stream_id = entry.next_stream_id.wrapping_add(1).max(1);
        entry.active_streams.insert(stream_id);
        let (pending, response) = PendingStream::new();
        entry.pending.insert(stream_id, pending);

        Ok(OpenStream {
            stream_id,
            tunnel_tx: entry.tx.clone(),
            response,
        })
    }

    pub async fn finish_stream(&self, tunnel_id: &str, stream_id: StreamId) {
        let mut inner = self.inner.lock().await;
        let finished = inner.tunnels.get_mut(tunnel_id).is_some_and(|entry| {
            let was_active = entry.active_streams.remove(&stream_id);
            entry.pending.remove(&stream_id);
            was_active
        });
        if finished {
            inner.counters.total_completed_responses += 1;
        }
    }

    pub async fn send_response_head(
        &self,
        tunnel_id: &str,
        stream_id: StreamId,
        head: ResponseHeadData,
    ) -> anyhow::Result<()> {
        let inner = self.inner.lock().await;
        let Some(pending) = inner
            .tunnels
            .get(tunnel_id)
            .and_then(|entry| entry.pending.get(&stream_id))
        else {
            anyhow::bail!("unknown stream");
        };
        pending.send_head(head).await
    }

    pub async fn send_response_body(
        &self,
        tunnel_id: &str,
        stream_id: StreamId,
        body: bytes::Bytes,
    ) {
        let inner = self.inner.lock().await;
        if let Some(pending) = inner
            .tunnels
            .get(tunnel_id)
            .and_then(|entry| entry.pending.get(&stream_id))
        {
            pending.send_body(body);
        }
    }

    pub async fn count_auth_reject(&self) {
        self.inner.lock().await.counters.auth_rejects += 1;
    }

    pub async fn count_rate_limit_reject(&self) {
        self.inner.lock().await.counters.rate_limit_rejects += 1;
    }

    pub async fn stats_snapshot(&self) -> StatsSnapshot {
        let inner = self.inner.lock().await;
        let active_streams = inner
            .tunnels
            .values()
            .map(|entry| entry.active_streams.len())
            .sum();

        StatsSnapshot {
            server_id: self.server_id.clone(),
            connected_tunnels: inner.tunnels.len(),
            active_streams,
            total_public_requests: inner.counters.total_public_requests,
            total_completed_responses: inner.counters.total_completed_responses,
            auth_rejects: inner.counters.auth_rejects,
            rate_limit_rejects: inner.counters.rate_limit_rejects,
            unknown_tunnel_rejects: inner.counters.unknown_tunnel_rejects,
            client_disconnects: inner.counters.client_disconnects,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stream_accounting_releases_capacity() {
        let registry = Registry::new(1);
        registry
            .register("alice".to_string(), TunnelSender::closed())
            .await
            .expect("register alice");

        let stream = registry.open_stream("alice").await.expect("first stream");
        assert_eq!(
            registry.open_stream("alice").await.unwrap_err(),
            OpenStreamError::CapacityReached
        );
        registry.finish_stream("alice", stream.stream_id).await;
        assert!(registry.open_stream("alice").await.is_ok());
    }

    #[tokio::test]
    async fn duplicate_tunnel_registration_is_rejected() {
        let registry = Registry::new(10);
        registry
            .register("alice".to_string(), TunnelSender::closed())
            .await
            .expect("first registration");

        let duplicate = registry
            .register("alice".to_string(), TunnelSender::closed())
            .await;

        assert!(duplicate.is_err());
        assert_eq!(registry.stats_snapshot().await.connected_tunnels, 1);
    }

    #[tokio::test]
    async fn stats_snapshot_counts_connected_tunnels() {
        let registry = Registry::new(10);
        registry
            .register("alice".to_string(), TunnelSender::closed())
            .await
            .expect("register alice");
        registry
            .register("bob".to_string(), TunnelSender::closed())
            .await
            .expect("register bob");

        let stats = registry.stats_snapshot().await;
        assert_eq!(stats.connected_tunnels, 2);
        assert_eq!(stats.active_streams, 0);
    }
}
