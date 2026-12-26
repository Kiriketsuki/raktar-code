use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};

use futures::io::{AsyncRead, AsyncWrite};
use raktar_host::{HostCall, HostEvent, HostHandle, HostReply, OutputStream, ProcessId};
use tokio::sync::{mpsc, oneshot};

pub(crate) async fn run_writer(
    host: HostHandle,
    process_id: ProcessId,
    mut receiver: mpsc::UnboundedReceiver<Vec<u8>>,
    done: oneshot::Sender<()>,
) {
    while let Some(bytes) = receiver.recv().await {
        let reply = host.call(HostCall::WriteInput { process_id, bytes }).await;
        if !matches!(reply, HostReply::InputWritten) {
            break;
        }
    }
    // Signal after queued writes reach the pipe so close can proceed.
    let _ = done.send(());
    // The process may have ended already. Close is best effort.
    let _ = host.call(HostCall::CloseInput { process_id }).await;
}

pub(crate) struct HostInputWriter {
    sender: Option<mpsc::UnboundedSender<Vec<u8>>>,
    done: Option<oneshot::Receiver<()>>,
}

impl HostInputWriter {
    pub(crate) fn new(sender: mpsc::UnboundedSender<Vec<u8>>, done: oneshot::Receiver<()>) -> Self {
        Self {
            sender: Some(sender),
            done: Some(done),
        }
    }
}

impl AsyncWrite for HostInputWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let Some(sender) = self.sender.as_ref() else {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        };
        if sender.send(buf.to_vec()).is_err() {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.sender = None;
        if let Some(done) = self.done.as_mut() {
            // The writer task exits on drop or error, so a closed channel also means done.
            let _ = futures::ready!(Pin::new(done).poll(cx));
            self.done = None;
        }
        Poll::Ready(Ok(()))
    }
}

pub(crate) struct HostOutputReader {
    receiver: mpsc::UnboundedReceiver<HostEvent>,
    current: Vec<u8>,
    offset: usize,
    closed: bool,
    exit_code: Arc<OnceLock<Option<i32>>>,
}

impl HostOutputReader {
    pub(crate) fn new(receiver: mpsc::UnboundedReceiver<HostEvent>) -> Self {
        Self {
            receiver,
            current: Vec::new(),
            offset: 0,
            closed: false,
            exit_code: Arc::new(OnceLock::new()),
        }
    }

    pub(crate) fn exit_code_handle(&self) -> Arc<OnceLock<Option<i32>>> {
        Arc::clone(&self.exit_code)
    }
}

impl AsyncRead for HostOutputReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        loop {
            if self.offset < self.current.len() {
                let remaining = self.current.len().saturating_sub(self.offset);
                let count = remaining.min(buf.len());
                if count == 0 {
                    return Poll::Ready(Ok(0));
                }
                let source = self.current.get(self.offset..self.offset + count);
                let target = buf.get_mut(..count);
                let (Some(source), Some(target)) = (source, target) else {
                    return Poll::Ready(Err(io::ErrorKind::Other.into()));
                };
                target.copy_from_slice(source);
                self.offset += count;
                return Poll::Ready(Ok(count));
            }
            if self.closed {
                return Poll::Ready(Ok(0));
            }
            match self.receiver.poll_recv(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    self.closed = true;
                    return Poll::Ready(Ok(0));
                }
                Poll::Ready(Some(HostEvent::Output { stream, bytes, .. })) => {
                    self.record_output(stream, &bytes);
                }
                Poll::Ready(Some(HostEvent::Exited { exit_code, .. })) => {
                    let _ = self.exit_code.set(exit_code);
                    // Spec 05 B146 and B151: keep Output events that arrive after Exited.
                    self.closed = true;
                    self.drain_exited_events();
                    if self.offset >= self.current.len() {
                        return Poll::Ready(Ok(0));
                    }
                }
            }
        }
    }
}

impl HostOutputReader {
    fn drain_exited_events(&mut self) {
        while let Ok(event) = self.receiver.try_recv() {
            self.accept_event(event);
        }
    }

    fn accept_event(&mut self, event: HostEvent) {
        match event {
            HostEvent::Output { stream, bytes, .. } => self.record_output(stream, &bytes),
            HostEvent::Exited { exit_code, .. } => {
                let _ = self.exit_code.set(exit_code);
            }
        }
    }

    fn record_output(&mut self, stream: OutputStream, bytes: &[u8]) {
        match stream {
            OutputStream::StandardOutput => self.current.extend_from_slice(bytes),
            OutputStream::StandardError => {}
        }
    }
}

impl Drop for HostOutputReader {
    fn drop(&mut self) {
        // Drain queued exit events before the receiver drops.
        self.drain_exited_events();
    }
}

#[cfg(test)]
mod tests {
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    use futures::io::AsyncWrite;
    use tokio::sync::{mpsc, oneshot};

    use super::HostInputWriter;

    #[test]
    fn close_waits_for_writer_task_before_returning() {
        let (input_tx, mut input_rx) = mpsc::unbounded_channel();
        let (done_tx, done_rx) = oneshot::channel();
        let mut writer = HostInputWriter::new(input_tx, done_rx);
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(
            Pin::new(&mut writer).poll_write(&mut cx, b"cancelled\n"),
            Poll::Ready(Ok(10))
        ));
        assert!(matches!(
            Pin::new(&mut writer).poll_close(&mut cx),
            Poll::Pending
        ));
        assert_eq!(input_rx.try_recv().ok(), Some(b"cancelled\n".to_vec()));
        assert!(input_rx.try_recv().is_err());
        done_tx.send(()).expect("signal writer drained");
        assert!(matches!(
            Pin::new(&mut writer).poll_close(&mut cx),
            Poll::Ready(Ok(()))
        ));
    }
}
