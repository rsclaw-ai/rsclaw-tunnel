use tokio::sync::{Mutex, mpsc, oneshot};

use crate::protocol::ControlFrame;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseHeadData {
    pub status: u16,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug)]
pub enum OutboundFrame {
    Control(ControlFrame),
    Binary(Vec<u8>),
}

#[derive(Debug)]
pub struct PendingStream {
    head_tx: Mutex<Option<oneshot::Sender<ResponseHeadData>>>,
    body_tx: mpsc::UnboundedSender<bytes::Bytes>,
}

#[derive(Debug)]
pub struct ResponseStream {
    head_rx: Option<oneshot::Receiver<ResponseHeadData>>,
    body_rx: mpsc::UnboundedReceiver<bytes::Bytes>,
}

impl PendingStream {
    pub fn new() -> (Self, ResponseStream) {
        let (head_tx, head_rx) = oneshot::channel();
        let (body_tx, body_rx) = mpsc::unbounded_channel();

        (
            Self {
                head_tx: Mutex::new(Some(head_tx)),
                body_tx,
            },
            ResponseStream {
                head_rx: Some(head_rx),
                body_rx,
            },
        )
    }

    pub async fn send_head(&self, head: ResponseHeadData) -> anyhow::Result<()> {
        let mut guard = self.head_tx.lock().await;
        let Some(tx) = guard.take() else {
            anyhow::bail!("response head already sent");
        };
        tx.send(head)
            .map_err(|_| anyhow::anyhow!("response receiver dropped"))
    }

    pub fn send_body(&self, chunk: bytes::Bytes) {
        let _ = self.body_tx.send(chunk);
    }

    pub fn finish(self) {}
}

impl ResponseStream {
    pub async fn recv_head(&mut self) -> Option<ResponseHeadData> {
        self.head_rx.take()?.await.ok()
    }

    pub async fn recv_body(&mut self) -> Option<bytes::Bytes> {
        self.body_rx.recv().await
    }

    pub fn into_body_receiver(self) -> mpsc::UnboundedReceiver<bytes::Bytes> {
        self.body_rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pending_stream_receives_head_and_body() {
        let (pending, mut response) = PendingStream::new();
        pending
            .send_head(ResponseHeadData {
                status: 200,
                headers: vec![("content-type".to_string(), "text/plain".to_string())],
            })
            .await
            .expect("send head");
        pending.send_body(bytes::Bytes::from_static(b"hello"));
        pending.finish();

        let head = response.recv_head().await.expect("head");
        assert_eq!(head.status, 200);
        assert_eq!(
            response.recv_body().await,
            Some(bytes::Bytes::from_static(b"hello"))
        );
        assert_eq!(response.recv_body().await, None);
    }
}
