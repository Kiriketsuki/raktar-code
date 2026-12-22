use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};

use futures::io::{AsyncRead, AsyncWrite};
use raktar_host::{
    EnvironmentVariable, HostCall, HostConfig, HostEvent, HostHandle, HostReply, HostTask,
    OutputStream, ProcessId, StartProcess,
};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

type Routes = Arc<Mutex<HashMap<ProcessId, mpsc::UnboundedSender<HostEvent>>>>;

#[derive(Clone)]
pub(crate) struct HostLink {
    handle: HostHandle,
    routes: Routes,
}

pub(crate) struct HostLinkTasks {
    pub(crate) links: HostLink,
    pub(crate) router_join: JoinHandle<()>,
    pub(crate) host_join: JoinHandle<()>,
}

pub(crate) fn spawn_host_link() -> HostLinkTasks {
    let HostTask {
        handle,
        events,
        join: host_join,
    } = raktar_host::spawn_host(HostConfig::default());
    let routes: Routes = Arc::new(Mutex::new(HashMap::new()));
    let router_routes = Arc::clone(&routes);
    let router_join = tokio::spawn(async move {
        let mut events = events;
        while let Some(event) = events.recv().await {
            route_event(&router_routes, event);
        }
    });
    HostLinkTasks {
        links: HostLink { handle, routes },
        router_join,
        host_join,
    }
}

fn route_event(routes: &Routes, event: HostEvent) {
    let process_id = event_process_id(&event);
    let sender = {
        let routes = lock_routes(routes);
        routes.get(&process_id).cloned()
    };
    let exited = matches!(event, HostEvent::Exited { .. });
    if let Some(sender) = sender
        && sender.send(event).is_err()
    {
        // The process reader was already dropped.
    }
    if exited {
        let mut routes = lock_routes(routes);
        routes.remove(&process_id);
    }
}

fn event_process_id(event: &HostEvent) -> ProcessId {
    match event {
        HostEvent::Output { process_id, .. } | HostEvent::Exited { process_id, .. } => *process_id,
    }
}

fn lock_routes(
    routes: &Routes,
) -> MutexGuard<'_, HashMap<ProcessId, mpsc::UnboundedSender<HostEvent>>> {
    match routes.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(crate) struct HostProcess {
    host: HostHandle,
    routes: Routes,
    process_id: ProcessId,
    input: Option<HostInputWriter>,
    output: Option<HostOutputReader>,
    stopped: bool,
}

impl HostProcess {
    pub(crate) async fn start(links: &HostLink, request: StartProcess) -> Result<Self, String> {
        match links.handle.call(HostCall::StartProcess(request)).await {
            HostReply::ProcessStarted { process_id } => {
                let (sender, receiver) = mpsc::unbounded_channel();
                {
                    let mut routes = lock_routes(&links.routes);
                    routes.insert(process_id, sender);
                }
                let (input_tx, input_rx) = mpsc::unbounded_channel();
                let writer_host = links.handle.clone();
                tokio::spawn(run_writer(writer_host, process_id, input_rx));
                Ok(Self {
                    host: links.handle.clone(),
                    routes: Arc::clone(&links.routes),
                    process_id,
                    input: Some(HostInputWriter {
                        sender: Some(input_tx),
                    }),
                    output: Some(HostOutputReader::new(receiver)),
                    stopped: false,
                })
            }
            HostReply::Error { error } => Err(error.message().to_string()),
            _ => Err("process start failed".to_string()),
        }
    }

    pub(crate) fn take_io(&mut self) -> Option<(HostInputWriter, HostOutputReader)> {
        let input = self.input.take()?;
        let output = self.output.take()?;
        Some((input, output))
    }

    pub(crate) async fn stop(mut self) {
        self.stop_inner().await;
    }

    async fn stop_inner(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.input = None;
        self.output = None;
        // The process may already be gone, so this stop needs no reply.
        let _ = self
            .host
            .call(HostCall::StopProcess {
                process_id: self.process_id,
                grace_ms: 0,
            })
            .await;
        let mut routes = lock_routes(&self.routes);
        routes.remove(&self.process_id);
    }
}

impl Drop for HostProcess {
    fn drop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.input = None;
        self.output = None;
        let host = self.host.clone();
        let routes = Arc::clone(&self.routes);
        let process_id = self.process_id;
        tokio::spawn(async move {
            // The dropped process may already be gone. Cleanup is best effort.
            let _ = host
                .call(HostCall::StopProcess {
                    process_id,
                    grace_ms: 0,
                })
                .await;
            let mut routes = lock_routes(&routes);
            routes.remove(&process_id);
        });
    }
}

async fn run_writer(
    host: HostHandle,
    process_id: ProcessId,
    mut receiver: mpsc::UnboundedReceiver<Vec<u8>>,
) {
    while let Some(bytes) = receiver.recv().await {
        let reply = host.call(HostCall::WriteInput { process_id, bytes }).await;
        if !matches!(reply, HostReply::InputWritten) {
            break;
        }
    }
    // The process may have ended already. Close is best effort.
    let _ = host.call(HostCall::CloseInput { process_id }).await;
}

pub(crate) struct HostInputWriter {
    sender: Option<mpsc::UnboundedSender<Vec<u8>>>,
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

    fn poll_close(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.sender = None;
        Poll::Ready(Ok(()))
    }
}

pub(crate) struct HostOutputReader {
    receiver: mpsc::UnboundedReceiver<HostEvent>,
    current: Vec<u8>,
    offset: usize,
    closed: bool,
}

impl HostOutputReader {
    fn new(receiver: mpsc::UnboundedReceiver<HostEvent>) -> Self {
        Self {
            receiver,
            current: Vec::new(),
            offset: 0,
            closed: false,
        }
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
                    if stream == OutputStream::StandardOutput {
                        self.current = bytes;
                        self.offset = 0;
                    }
                }
                Poll::Ready(Some(HostEvent::Exited { .. })) => {
                    self.closed = true;
                    return Poll::Ready(Ok(0));
                }
            }
        }
    }
}

pub(crate) fn environment_variables(
    settings: &[raktar_messages::LocalAgentEnvironmentVariable],
) -> Vec<EnvironmentVariable> {
    settings
        .iter()
        .map(|variable| EnvironmentVariable {
            name: variable.name.clone(),
            value: variable.value.clone(),
        })
        .collect()
}
