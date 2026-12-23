use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::StreamExt as _;
use futures::channel::mpsc;
use futures::io::{AsyncRead, AsyncWrite};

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
            let text = String::from_utf8_lossy(&line[..line.len() - 1]).into_owned();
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
        self.get_mut().sender = None;
        Poll::Ready(Ok(()))
    }
}

pub async fn write_line(writer: &mut MemoryWriter, line: &str) -> io::Result<()> {
    use futures::AsyncWriteExt as _;
    writer.write_all(line.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}
