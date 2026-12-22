use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::StreamExt as _;
use futures::channel::mpsc;
use futures::io::{AsyncRead, AsyncWrite};

use super::timeout::block_on_with_timeout;

pub struct PipeEnd {
    pub reader: MemoryReader,
    pub writer: MemoryWriter,
}

pub fn memory_pipe() -> (PipeEnd, PipeEnd) {
    let (client_tx, agent_rx) = mpsc::unbounded();
    let (agent_tx, client_rx) = mpsc::unbounded();
    let client = PipeEnd {
        reader: MemoryReader::new(client_rx),
        writer: MemoryWriter::new(client_tx),
    };
    let agent = PipeEnd {
        reader: MemoryReader::new(agent_rx),
        writer: MemoryWriter::new(agent_tx),
    };
    (client, agent)
}

pub struct MemoryReader {
    receiver: mpsc::UnboundedReceiver<String>,
    pending: Vec<u8>,
}

impl MemoryReader {
    fn new(receiver: mpsc::UnboundedReceiver<String>) -> Self {
        Self {
            receiver,
            pending: Vec::new(),
        }
    }

    pub async fn next_line(&mut self) -> Option<String> {
        self.receiver.next().await
    }
}

impl AsyncRead for MemoryReader {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.pending.is_empty() {
            match this.receiver.poll_next_unpin(cx) {
                Poll::Ready(Some(line)) => {
                    let mut bytes = line.into_bytes();
                    bytes.push(b'\n');
                    this.pending = bytes;
                }
                Poll::Ready(None) => return Poll::Ready(Ok(0)),
                Poll::Pending => return Poll::Pending,
            }
        }
        let count = this.pending.len().min(buf.len());
        buf[..count].copy_from_slice(&this.pending[..count]);
        this.pending.drain(..count);
        Poll::Ready(Ok(count))
    }
}

pub struct MemoryWriter {
    sender: Option<mpsc::UnboundedSender<String>>,
    buffer: Vec<u8>,
}

impl MemoryWriter {
    fn new(sender: mpsc::UnboundedSender<String>) -> Self {
        Self {
            sender: Some(sender),
            buffer: Vec::new(),
        }
    }

    pub fn close(&mut self) {
        self.sender = None;
    }
}

impl AsyncWrite for MemoryWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        this.buffer.extend_from_slice(buf);
        while let Some(index) = this.buffer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = this.buffer.drain(..=index).collect();
            let text = String::from_utf8_lossy(&line[..line.len() - 1])
                .trim_end_matches('\r')
                .to_owned();
            let Some(sender) = this.sender.as_ref() else {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "memory pipe closed",
                )));
            };
            if sender.unbounded_send(text).is_err() {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "memory pipe closed",
                )));
            }
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().close();
        Poll::Ready(Ok(()))
    }
}

pub async fn write_line(writer: &mut MemoryWriter, line: &str) -> io::Result<()> {
    use futures::AsyncWriteExt as _;
    writer.write_all(line.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}

pub(super) fn extract_id(line: &str) -> Option<&str> {
    let start = line.find("\"id\":\"")? + "\"id\":\"".len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

pub(super) fn extract_method(line: &str) -> Option<&str> {
    let start = line.find("\"method\":\"")? + "\"method\":\"".len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

pub async fn raw_malformed_response(mut peer: PipeEnd) {
    let Some(request) = peer.reader.next_line().await else {
        return;
    };
    let Some(id) = extract_id(&request) else {
        return;
    };
    let line = format!("{{\"jsonrpc\":\"2.0\",\"id\":\"{id}\",\"result\":17}}");
    write_line(&mut peer.writer, &line)
        .await
        .expect("write malformed response");
    while peer.reader.next_line().await.is_some() {}
}

pub async fn raw_close_after_first_request(mut peer: PipeEnd) {
    // The peer closes next, so no request needs an answer.
    let _ = peer.reader.next_line().await;
    peer.writer.close();
    while peer.reader.next_line().await.is_some() {}
}

pub async fn raw_silent_peer(mut peer: PipeEnd) {
    while peer.reader.next_line().await.is_some() {}
}

pub async fn raw_delete_timeout_peer(mut peer: PipeEnd) {
    const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":"__ID__","result":{"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"delete":{}}},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}}"#;
    const NEW_SESSION: &str =
        r#"{"jsonrpc":"2.0","id":"__ID__","result":{"sessionId":"native-12"}}"#;
    while let Some(line) = peer.reader.next_line().await {
        let Some(method) = extract_method(&line) else {
            continue;
        };
        let Some(id) = extract_id(&line) else {
            continue;
        };
        let response = match method {
            "initialize" => INITIALIZE.replace("__ID__", id),
            "session/new" => NEW_SESSION.replace("__ID__", id),
            _ => continue,
        };
        write_line(&mut peer.writer, &response)
            .await
            .expect("write raw response");
    }
}

pub fn run_raw_scenario<PF, P, F, T>(
    peer_builder: PF,
    acp_options: raktar_provider_acp::AcpOptions,
    body: F,
) -> T
where
    PF: FnOnce(PipeEnd) -> P,
    P: std::future::Future<Output = ()>,
    F: AsyncFnOnce(Result<raktar_provider_acp::AcpConnection, raktar_provider_acp::AcpError>) -> T,
{
    let (client_pipe, agent_pipe) = memory_pipe();
    let peer_future = peer_builder(agent_pipe);
    let body_future = async move {
        let connection = raktar_provider_acp::AcpConnection::open(
            client_pipe.writer,
            client_pipe.reader,
            acp_options,
        )
        .await;
        body(connection).await
    };
    let ((), result) = block_on_with_timeout(futures::future::join(peer_future, body_future));
    result
}
